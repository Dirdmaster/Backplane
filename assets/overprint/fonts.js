// The SDK's same-origin font contract is carried through Backplane's existing
// authenticated thread endpoint. No key or arbitrary upstream URL reaches a client.
let current;
export function configureFontBridge(thread,path) {
  current={thread,path};
  if(window.__backplaneOverprintFonts)return;
  const nativeFetch=window.fetch.bind(window);
  window.fetch=async(input,init)=>{
    const url=new URL(typeof input==='string'||input instanceof URL?input:input.url,window.location.href);
    if(url.origin!==window.location.origin||!['/api/fonts/catalog','/api/fonts/file'].includes(url.pathname)||!current)return nativeFetch(input,init);
    const context=current,method=(init?.method||(input instanceof Request?input.method:'GET')).toUpperCase();
    if(method!=='GET')return new Response('Use GET to request fonts.',{status:405});
    const response=await nativeFetch('/overprint?thread='+encodeURIComponent(context.thread),{method:'POST',credentials:'same-origin',headers:{'Content-Type':'application/json'},signal:init?.signal,body:JSON.stringify({thread:context.thread,op:'font',path:context.path,request:url.pathname+url.search})});
    if(!response.ok)return response;
    const result=await response.json();
    if(!result.ok)return new Response(JSON.stringify({statusMessage:result.error||'Font service unavailable.'}),{status:result.code||503,headers:{'Content-Type':'application/json'}});
    if(typeof result.body!=='string'||result.body.length>6_000_000||!Number.isInteger(result.status)||result.status<100||result.status>599)throw Error('Invalid font service response.');
    const bytes=Uint8Array.from(atob(result.body),c=>c.charCodeAt(0));
    return new Response(bytes,{status:result.status,headers:{'Content-Type':result.contentType||'application/octet-stream','Cache-Control':'no-store','X-Content-Type-Options':'nosniff'}});
  };
  window.__backplaneOverprintFonts=true;
}
