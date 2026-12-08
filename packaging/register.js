if (window.isSecureContext && "serviceWorker" in navigator) {
    navigator.serviceWorker.register(new URL("./sw.js", document.baseURI), { updateViaCache: "none" })
        .catch(error => console.warn("Layr offline installation failed", error));
}
