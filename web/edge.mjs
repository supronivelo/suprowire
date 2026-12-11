// The website workflow publishes to this GitHub Pages project over HTTPS.
const pages = "https://supronivelo.github.io/suprowire";
const canonical = "https://www.suprowire.dev";

export default {
  async fetch(request) {
    const url = new URL(request.url);
    if (!["suprowire.dev", "www.suprowire.dev"].includes(url.hostname)) {
      return new Response("Not found", { status: 404 });
    }
    if (url.origin !== canonical) {
      return Response.redirect(canonical + url.pathname + url.search, 301);
    }
    if (!["GET", "HEAD"].includes(request.method)) {
      return new Response(null, { status: 405, headers: { Allow: "GET, HEAD" } });
    }
    // Only public paths staged by website.yml. Language selection runs in the browser.
    const path = url.pathname;
    if (!["/", "/index.html", "/site.js", "/site.css"].includes(path) &&
        !/^\/assets\/(?:[\w-]+\/)*[\w-]+\.[\w-]+$/.test(path)) {
      return new Response("Not found", { status: 404 });
    }
    // Do not forward cookies, user headers, query strings or upstream redirects.
    const page = await fetch(pages + (path === "/index.html" ? "/" : path), {
      method: request.method, redirect: "manual", cache: "no-store"
    });
    if (page.status >= 300 && page.status < 400) {
      return new Response("Site updating", { status: 503, headers: { "Retry-After": "30" } });
    }
    // Pages already has a CDN. Keep unversioned assets fresh after a push.
    const response = new Response(page.body, page);
    response.headers.set("Cache-Control", page.ok ? "public, max-age=60" : "no-store");
    return response;
  }
};
