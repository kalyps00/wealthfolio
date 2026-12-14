// [CUSTOM] Minimal privacy-safe PWA Service Worker for self-hosted web mode.
// Intentionally does NOT cache /api/* responses or financial data in Cache Storage.

self.addEventListener("install", () => {
  self.skipWaiting();
});

self.addEventListener("activate", (event) => {
  event.waitUntil(self.clients.claim());
});

self.addEventListener("fetch", () => {
  // Pass-through to network so authenticated API and fresh assets always come live from RPi 5.
});

