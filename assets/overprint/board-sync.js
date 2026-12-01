// One bounded read at a time; a late reply can never replace a different board.
export function startBoardSync({current,request,ready,apply,report,interval=1500}) {
 const lifetime=new AbortController();let timer,token,owner;
 async function tick(){
  try {
   const session=current();
   if(!session || !ready(session))return;
   if(owner!==session){owner=session;token=undefined;}
   const result=await request({op:'observe',path:session.path,token},lifetime.signal);
   if(lifetime.signal.aborted || current()!==session || !ready(session))return;
   if(!result.changed)return;
   if(['ipc','plugin'].includes(session.liveMode) && result.mode!=='ipc')throw Error('KiCad disconnected. Keeping the last live board; reconnect KiCad or explicitly Refresh PCB to use the saved file.');
   if(await apply(session,result,lifetime.signal)!==false){token=result.token;session.liveMode=result.mode;}
  }catch(error){if(!lifetime.signal.aborted)report(error.message);}
  finally{if(!lifetime.signal.aborted)timer=setTimeout(tick,interval);}
 }
 void tick();
 return ()=>{lifetime.abort();clearTimeout(timer);};
}
