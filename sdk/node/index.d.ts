/// <reference types="node" />
export type Value = null | boolean | number | bigint | string | Buffer;
export type Signed = { readonly type:'i64'; readonly value:bigint };
export function int64(value:bigint):Signed;
export function pqOwnerCapability():number;
export function pqCompressionCapability():number;
export function generatePqOwner():{publicKey:Buffer,privateKey:Buffer};
export interface Options { create?: boolean; password?: Buffer | null; key?: Buffer | null; journaled?: boolean; compression?:boolean; pqOnly?: {publicKey:Buffer,privateKey?:Buffer,anchor?:Buffer}; }
export interface RemoteOptions { address:string; hostname:string; caFile:string; username:string; password:Buffer; dbIdentity?:string|Buffer|null; privateKeyDER?:Buffer|null; timeoutMS?:number; allowClassicalTLS?:boolean; }
export interface Bounds {maxRows?:number;maxBytes?:number;}
export interface Event { kind: number; affected: bigint; values: Value[]; }
declare class Handle {
  execute(sql:string, params?:(Value|Signed)[], visit?:(event:Event)=>boolean|void|null,bounds?:Bounds):void;
  each(sql:string, params:(Value|Signed)[], visit:(row:Value[])=>boolean|void,bounds?:Bounds):void;
  query(sql:string, params?:(Value|Signed)[], limit?:number):Value[][];
  executeAtomicBatch(sql:string, params?:(Value|Signed)[], visit?:(event:Event)=>boolean|void|null,bounds?:Bounds):void;
  nativeGeneration():bigint;
  captureRollbackAnchor():Buffer;
  rotatePqOwner(publicKey:Buffer):bigint;
  freshPqCopy(destination:string,owner:{publicKey:Buffer,privateKey:Buffer}):Buffer;
  check():{tables:bigint,records:bigint};
  close():void;
}
export class Database extends Handle { constructor(file:string,options?:Options); }
export class RemoteDatabase extends Handle { constructor(options:RemoteOptions); }
