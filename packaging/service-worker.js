// Release packaging replaces these two values after Trunk finalizes every asset.
const version = "__VERSION__";
const assets = __MANIFEST__;
const scope = self.registration.scope;
const prefix = "layr-shell:" + scope + ":";
const cacheName = prefix + version;
const index = new URL("index.html", scope).href;
const files = new Map(Object.entries(assets).map(([path, integrity]) => [
    new URL(path, scope).href, integrity,
]));
let development = false;

self.addEventListener("install", event => {
    event.waitUntil((async () => {
        const cache = await caches.open(cacheName);
        try {
            await cache.addAll(Array.from(files, ([url, integrity]) =>
                new Request(url, { integrity, cache: "reload", credentials: "same-origin" })));
        } catch (error) {
            await caches.delete(cacheName);
            throw error;
        }
    })());
});

async function clearVersions(keep) {
    const keys = await caches.keys();
    await Promise.all(keys.filter(key => key.startsWith(prefix) && key !== keep)
        .map(key => caches.delete(key)));
}

self.addEventListener("activate", event => {
    event.waitUntil((async () => {
        await clearVersions(cacheName);
        await self.clients.claim();
    })());
});

async function navigation(request) {
    // A Trunk development server can reuse the same origin as a former release.
    // A short probe recognizes it while keeping HTML paired with its active bundle.
    const abort = new AbortController();
    const timeout = setTimeout(() => abort.abort(), 1800);
    try {
        const response = await fetch(request, { cache: "no-store", signal: abort.signal });
        if (response.headers.get("X-Layr-Development") === "1") {
            development = true;
            await self.registration.unregister();
            await clearVersions();
            return response;
        }
    } catch {
        // Cold offline navigation uses the verified local shell.
    } finally {
        clearTimeout(timeout);
    }
    return (await (await caches.open(cacheName)).match(index)) || Response.error();
}

self.addEventListener("fetch", event => {
    const request = event.request;
    if (development || request.method !== "GET") return;
    const url = new URL(request.url);
    url.search = "";
    url.hash = "";
    if (request.mode === "navigate" && (url.href === scope || url.href === index)) {
        event.respondWith(navigation(request));
    } else if (files.has(url.href)) {
        event.respondWith((async () => {
            const hit = await (await caches.open(cacheName)).match(url.href);
            if (!hit) return fetch(request);
            if (request.url === hit.url) return hit;
            // Firefox uses the response URL as WorkerLocation. A response without
            // its own URL inherits the request's fingerprint and worker mode.
            const headers = new Headers(hit.headers);
            headers.delete("Content-Encoding");
            headers.delete("Content-Length");
            return new Response(hit.body, { status: hit.status, statusText: hit.statusText, headers });
        })());
    }
});
