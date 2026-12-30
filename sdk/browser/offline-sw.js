// Optional demo-only service worker. Register in a dedicated application path;
// cache only immutable SDK assets, never API responses or database material.
const cacheName='atomdb-browser-demo-0.4.2-opfs1';
const pqFile='./atomdb-pq-reactor.wasm';
const files=['./','./index.html','./client.mjs','./worker.mjs','./atomdb.wasm','./atomdb-reactor.wasm','./storage-lock.mjs','./session-worker.mjs','./session.mjs','./packed.mjs',...['index','wasi','fd','fs_mem','fs_opfs','wasi_defs','debug','strace'].map(x=>'./vendor/'+x+'.js')];
self.addEventListener('install',e=>e.waitUntil((async()=>{const c=await caches.open(cacheName);await c.addAll(files);const pq=await fetch(new URL(pqFile,self.registration.scope));if(pq.ok&&pq.headers.get('content-type')?.includes('application/wasm'))await c.put(pqFile,pq);await self.skipWaiting();})()));
self.addEventListener('activate',e=>e.waitUntil((async()=>{await caches.delete('atomdb-browser-demo-0.4.1-opfs1');await caches.delete('atomdb-browser-demo-0.4.1-opfs2');await caches.delete('atomdb-browser-demo-0.4.1-opfs3');await caches.delete('atomdb-browser-demo-0.4.1-opfs4');await self.clients.claim();})()));
self.addEventListener('fetch',e=>{if(e.request.method!=='GET'||![...files,pqFile].some(f=>new URL(f,self.registration.scope).href===e.request.url))return;e.respondWith((async()=>{const c=await caches.open(cacheName);return await c.match(e.request)||fetch(e.request);})());});
