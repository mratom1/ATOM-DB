// Persistent native encrypted relational session. Use one instance per database.
export class AtomDbSession {
  #worker=new Worker(new URL('./session-worker.mjs',import.meta.url),{type:'module'});#id=0;#pending=null;#dead=false;
  constructor(){this.#worker.onmessage=({data})=>{const p=this.#pending;if(!p||p.id!==data.id)return;this.#pending=null;if(data.error)p.reject(Error(data.error));else p.resolve(data.result);};this.#worker.onerror=e=>{const p=this.#pending;this.terminate();p?.reject(Error(e.message||'native worker failed'));};}
  #call(op,data={}){if(this.#dead)return Promise.reject(Error('session terminated'));if(this.#pending)return Promise.reject(Error('one operation at a time'));return new Promise((resolve,reject)=>{const id=++this.#id;this.#pending={id,resolve,reject};try{this.#worker.postMessage({id,op,...data});}catch(e){this.#pending=null;reject(e);}});}
  open(options){return this.#call('open',options);}
  generateOwnerKeypair(){return this.#call('keygen');}
  captureAnchor(){return this.#call('anchor');}
  rotateOwner(publicKey){return this.#call('rotateOwner',{publicKey});}
  query(sql,params=[]){return this.#call('query',{sql,params,atomic:false});}
  queryPacked(sql,params=[]){return this.#call('queryPacked',{sql,params});}
  atomic(sql,params=[]){return this.#call('query',{sql,params,atomic:true});}
  check(){return this.#call('check');}
  bulkInsertSorted(table,rows){return this.#call('bulk',{table,rows});}
  async close(){try{return await this.#call('close');}finally{this.terminate();}}
  terminate(){this.#dead=true;this.#worker.terminate();const p=this.#pending;this.#pending=null;p?.reject(Error('worker terminated; verify commit outcome'));}
}

export {readPackedRows} from './packed.mjs';
