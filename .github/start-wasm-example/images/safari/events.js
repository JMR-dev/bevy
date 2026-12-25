// Tells the server what happens in the page, as it happens. If the page freezes, WebDriver can't ask
// it any more, and what it recorded is lost.

/**
 * Sends one line, and only returns once the server has it. An asynchronous request could still wait in
 * the page when that freezes, even one from a worker, since WebKit loads those on the page's thread.
 */
export function sendEvent(text) {
  const seconds = (performance.now() / 1000).toFixed(2);
  const request = new XMLHttpRequest();
  request.open('POST', '/events', false);
  request.send(`${seconds} ${text}`);
}
