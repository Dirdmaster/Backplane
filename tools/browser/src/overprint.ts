// One bounded, ephemeral controller request. It never uses the person's browser
// profile and never downloads a browser or sends board contents off this hub.
import { chromium } from './playwright.ts';
import { findChromium } from './chromium.ts';
import type { Browser } from 'playwright-core';

const MAX_INPUT = 64 * 1024 * 1024;
const MAX_RUNTIME = 30_000;

export function loopbackOrigin(value: unknown): string {
  if (typeof value !== 'string') throw new Error('A loopback origin is required.');
  const url = new URL(value);
  if (!['http:', 'https:'].includes(url.protocol) || !['127.0.0.1', '[::1]', 'localhost'].includes(url.hostname)
    || url.username || url.password || url.pathname !== '/' || url.search || url.hash) throw new Error('A loopback origin is required.');
  return url.origin;
}

export const OVERPRINT_TOOLS = ['overprint_inspect','overprint_add_svg','overprint_place','overprint_transform','overprint_remove','overprint_replace_svg','overprint_recolor','overprint_background','overprint_layer','overprint_text','overprint_preview'];
export function validateBackgroundInput(input: any) {
  loopbackOrigin(input?.origin);
  if(typeof input.thread!=='string'||!input.thread||input.thread.length>200||!/^[-A-Za-z0-9_]+$/.test(input.thread))throw new Error('A valid thread is required.');
  if (!OVERPRINT_TOOLS.includes(input.tool) || !input.args || typeof input.args !== 'object' || Array.isArray(input.args)) throw new Error('Invalid artwork command.');
  return input;
}

async function readInput(): Promise<any> {
  const chunks: Buffer[] = [];
  let size = 0;
  for await (const chunk of process.stdin) {
    const bytes = Buffer.from(chunk);
    size += bytes.length;
    if (size > MAX_INPUT) throw new Error('Background artwork input exceeds the size limit.');
    chunks.push(bytes);
  }
  return JSON.parse(Buffer.concat(chunks).toString('utf8'));
}

export async function runOverprint(): Promise<void> {
  let browser: Browser | undefined;
  let stopped = false;
  let launching: Promise<Browser> | undefined;
  let rejectCancellation: (reason: Error) => void = () => {};
  const cancellation = new Promise<never>((_, reject) => { rejectCancellation = reject; });
  const cancel = () => { stopped = true; rejectCancellation(new Error('Background artwork request cancelled.')); };
  process.on('SIGTERM',cancel);
  process.on('SIGINT',cancel);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let deadlineTimer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error('Background artwork request timed out.')), MAX_RUNTIME);
  });
  // Closing a browser should be quick; this final bound also covers a stuck
  // browser transport after the request's normal finally block begins.
  const hardStop = setTimeout(() => process.exit(1), MAX_RUNTIME + 2000);
  try {
    const task = async () => {
      const input = validateBackgroundInput(await readInput());
      if (stopped) throw new Error('Background artwork request timed out.');
      const origin = loopbackOrigin(input.origin);
      if (typeof input.token !== 'string' || !input.token || input.token.length > 4096 || /[\r\n]/.test(input.token)) throw new Error('A valid hub pairing token is required.');
      if (!Number.isFinite(input.deadline) || input.deadline <= Date.now() || input.deadline > Date.now() + MAX_RUNTIME) throw new Error('A deadline within 30 seconds is required.');
      if (!input.opened || typeof input.opened.source !== 'string' || typeof input.opened.path !== 'string' || typeof input.opened.sourceHash !== 'string') throw new Error('An opened board is required.');
      const executablePath = findChromium();
      if (!executablePath) throw new Error('Background artwork needs installed Chrome. Install Google Chrome or set BACKPLANE_CHROME.');
      const expired = new Promise<never>((_, reject) => { deadlineTimer = setTimeout(() => reject(new Error('This artwork command expired. Inspect before retrying.')), Math.max(1,input.deadline-Date.now())); });
      const execute = async () => {
        launching = chromium.launch({executablePath,headless:true,handleSIGTERM:false,handleSIGINT:false,timeout:Math.max(1,input.deadline-Date.now())});
        browser = await launching;
        if (stopped || Date.now() >= input.deadline) { await browser.close(); throw new Error('This artwork command expired. Inspect before retrying.'); }
        const context = await browser.newContext({serviceWorkers:'block'});
        await context.route('**/*', route => {
          const url = new URL(route.request().url());
          return url.origin === origin || ['blob:','data:'].includes(url.protocol) ? route.continue() : route.abort();
        });
        await context.routeWebSocket('**/*', socket => socket.close());
        await context.setExtraHTTPHeaders({Authorization:`Bearer ${input.token}`});
        const page = await context.newPage();
        await page.goto(`${origin}/overprint-pane/background.html`,{waitUntil:'load',timeout:Math.max(1,input.deadline-Date.now())});
        await page.waitForFunction(() => typeof (window as any).executeOverprintBackground === 'function',undefined,{timeout:Math.max(1,input.deadline-Date.now())});
        return await page.evaluate(({opened,tool,args,deadline,thread}) => (window as any).executeOverprintBackground({opened,tool,args,deadline,thread}),{opened:input.opened,tool:input.tool,args:input.args,deadline:input.deadline,thread:input.thread});
      };
      return await Promise.race([execute(),expired]);
    };
    const result = await Promise.race([task(),timeout,cancellation]);
    process.stdout.write(JSON.stringify(result)+'\n');
  } catch (error: any) {
    process.stdout.write(JSON.stringify({result:{ok:false,error:String(error?.message ?? error).split('\n')[0]}})+'\n');
    process.exitCode = 1;
  } finally {
    stopped = true;
    clearTimeout(timer);
    clearTimeout(deadlineTimer);
    // Own this ephemeral browser's shutdown, including cancellation while
    // Chromium is still launching. The process-exit fallback is bounded.
    const cleanupStop = setTimeout(() => process.exit(1),2000);
    try {
      const owned = browser ?? await launching?.catch(() => undefined);
      if (owned) await owned.close().catch(() => {});
    } finally {
      clearTimeout(cleanupStop);
      clearTimeout(hardStop);
      process.removeListener('SIGTERM',cancel);
      process.removeListener('SIGINT',cancel);
    }
  }
}
