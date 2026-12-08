// Keep all three worker requests on the build selected by the Rust UI.
const asset = (name) => {
    const url = new URL(name, self.location.href);
    url.search = self.location.search;
    return url.href;
};
importScripts(asset("pixlr-worker.js"));
wasm_bindgen({ module_or_path: asset("pixlr-worker_bg.wasm") });
