// Hands this page's URL (authorization code and state) to app.js, which holds
// the pending login, then closes the popup. See oauthCallback() in app.js.
const channel = new BroadcastChannel("matrix-year-oauth");
channel.postMessage(location.href);
channel.close();
window.close();
