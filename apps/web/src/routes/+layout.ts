// The dashboard is a client-rendered static site: prerender the shell and let
// the browser hydrate it, with `200.html` as the SPA fallback for hosts that
// rewrite unknown paths.
export const prerender = true;
export const ssr = false;
