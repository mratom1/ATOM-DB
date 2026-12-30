// Required, physical OPFS lock file covers the create/existence/sidecar window.
// Web Locks, where available, are an additional cross-version cooperative guard.
export async function acquireDatabase(name){
  if(!/^[a-zA-Z0-9_-]{1,64}$/.test(name))throw Error('invalid database name');
  if(!self.isSecureContext||!navigator.storage?.getDirectory||!self.crypto?.getRandomValues)throw Error(`unsupported browser storage: secure=${self.isSecureContext}; opfs=${typeof navigator.storage?.getDirectory}; crypto=${typeof self.crypto?.getRandomValues}; webLocks=${!!navigator.locks}`);
  let releaseWeb=()=>{};let handle;
  try{
    if(navigator.locks?.request){await new Promise((resolve,reject)=>{
      navigator.locks.request('atomdb-opfs-v1:'+name,{mode:'exclusive',ifAvailable:true},lock=>{
        if(!lock){reject(Error('database already locked in another browser context'));return;}
        return new Promise(done=>{releaseWeb=done;resolve();});
      }).catch(reject);
    });}
    const root=await navigator.storage.getDirectory();const parent=await root.getDirectoryHandle('atomdb-v1',{create:true});const dir=await parent.getDirectoryHandle(name,{create:true});
    const sentinel=await dir.getFileHandle('entry.lock',{create:true});
    if(!sentinel.createSyncAccessHandle)throw Error('exclusive OPFS synchronous access handle unavailable');
    try{handle=await sentinel.createSyncAccessHandle();}catch(e){throw Error('database already locked or OPFS access denied: '+e.name);}
    let closed=false;return {dir,close(){if(closed)return;closed=true;try{handle.close();}finally{releaseWeb();}}};
  }catch(e){try{handle?.close();}finally{releaseWeb();}throw e;}
}
