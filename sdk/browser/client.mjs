// Browser-only offline local ATOM DB SDK. Always serves the native WASM worker
// from the developer's own origin, not from a vendor relay.
export class AtomDbBrowser {
  #worker; #next=0; #pending=null; #closed=false;
  constructor(name){if(!/^[a-zA-Z0-9_-]{1,64}$/.test(name))throw Error('invalid database name');this.name=name;this.#worker=new Worker(new URL('./worker.mjs',import.meta.url),{type:'module'});this.#worker.onmessage=({data})=>{if(!this.#pending||data.id!==this.#pending.id)return;const p=this.#pending;this.#pending=null;if(data.error)p.reject(Error(data.error));else p.resolve(data.result);};this.#worker.onerror=e=>{const p=this.#pending;this.close();p?.reject(Error(e.message||'worker failed; verify commit outcome'));};}
  execute(command,args=[],password){if(this.#closed)return Promise.reject(Error('closed'));if(this.#pending)return Promise.reject(Error('another operation pending'));const id=++this.#next;return new Promise((resolve,reject)=>{this.#pending={id,resolve,reject};try{this.#worker.postMessage({id,name:this.name,command,args,password});}catch(e){this.#pending=null;reject(e);}});}
  close(){if(this.#closed)return;this.#closed=true;this.#worker.terminate();const p=this.#pending;this.#pending=null;p?.reject(Error('worker terminated; verify commit outcome before retry'));}
}
