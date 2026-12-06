const token = location.hash.slice(1);
history.replaceState(null, "", location.pathname);

const screen = document.querySelector("#screen");
const status = document.querySelector("#status");
const context = screen.getContext("2d");
const pixels = context.createImageData(screen.width, screen.height);
let active = /^[a-f0-9]{32}$/.test(token);
let busy = false;
let timer;

function blank(message) {
  context.clearRect(0, 0, screen.width, screen.height);
  status.textContent = message;
  status.removeAttribute("data-live");
}

function render(bytes) {
  if (bytes.byteLength !== screen.width * screen.height * 2) {
    throw new Error("Invalid frame size");
  }
  const source = new DataView(bytes);
  for (let i = 0; i < pixels.data.length; i += 4) {
    const word = source.getUint16(i / 2, true);
    const r = word >> 11;
    const g = (word >> 5) & 63;
    const b = word & 31;
    pixels.data[i] = (r << 3) | (r >> 2);
    pixels.data[i + 1] = (g << 2) | (g >> 4);
    pixels.data[i + 2] = (b << 3) | (b >> 2);
    pixels.data[i + 3] = 255;
  }
  context.putImageData(pixels, 0, 0);
  status.textContent = "View only";
  status.setAttribute("data-live", "");
}

async function refresh() {
  clearTimeout(timer);
  if (!active || busy || document.hidden) return;
  busy = true;
  try {
    const response = await fetch("/frame", {
      cache: "no-store",
      headers: { Authorization: "Bearer " + token },
      signal: AbortSignal.timeout(2000),
    });
    if (response.status === 204) {
      blank("Waiting for screen");
    } else if (response.ok) {
      const bytes = await response.arrayBuffer();
      if (!document.hidden) render(bytes);
    } else {
      throw new Error("Viewer ended");
    }
  } catch {
    blank("Disconnected. Reopen from megaLink.");
    active = false;
  } finally {
    busy = false;
    if (active && !document.hidden) timer = setTimeout(refresh, 240);
  }
}

document.addEventListener("visibilitychange", () => {
  if (document.hidden) {
    clearTimeout(timer);
    blank("Paused");
  } else if (active) {
    refresh();
  } else {
    blank("Disconnected. Reopen from megaLink.");
  }
});
window.addEventListener("pagehide", () => blank("Viewer closed"));

if (active) refresh();
else blank("Open the link from megaLink.");
