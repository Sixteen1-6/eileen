// Runs a line of script in the page whose address ends with a word, as if the user had clicked. It never merges.
const [port, word, script] = process.argv.slice(2);
const pages = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
const page = pages.find((page) => page.type === "page" && page.url.includes(`?${word}`));
if (!page) {
  console.log("  no such page among", pages.map((page) => page.url).join(" "));
  process.exit(0);
}
const socket = new WebSocket(page.webSocketDebuggerUrl);
socket.onopen = () => socket.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression: script, awaitPromise: true, userGesture: true, returnByValue: true } }));
socket.onmessage = (message) => {
  const { result, error } = JSON.parse(message.data);
  console.log("  the page:", error?.message ?? result?.exceptionDetails?.exception?.description ?? result?.result?.value);
  process.exit(0);
};
setTimeout(() => { console.log("  the page does not answer"); process.exit(0); }, 8000);
