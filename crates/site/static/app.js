const main = document.querySelector("main");
const search = document.querySelector("[name=q]");
const scan = document.querySelector("#scan");
const LEFT =
  "0001101 0011001 0010011 0111101 0100011 " +
  "0110001 0101111 0111011 0110111 0001011";
const PARITIES = "000000 001011 001101 001110 010011 011001 011100 010101 010110 011010";
let typing = 0;
let request = new AbortController();

const reverse = (text) => [...text].reverse().join("");
const invert = (text) => text.replace(/./g, (bit) => 1 - bit);

function bars(digits) {
  const codes = LEFT.split(" ");
  const parity = digits.length === 13 ? PARITIES.split(" ")[digits[0]] : "0000";
  const shown = digits.slice(-2 * parity.length);
  const modules = [...shown].map((digit, index) => {
    if (index >= parity.length) return invert(codes[digit]);
    return parity[index] === "0" ? codes[digit] : reverse(invert(codes[digit]));
  });
  const [left, right] = [modules.slice(0, parity.length), modules.slice(parity.length)];
  return `101${left.join("")}01010${right.join("")}101`;
}

customElements.define("bar-code", class extends HTMLElement {
  connectedCallback() {
    const digits = this.textContent.trim();
    if (this.firstElementChild || !/^(\d{8}|\d{13})$/.test(digits)) return;

    const pattern = bars(digits);
    const lines = [...pattern].map((bit, x) => (bit === "1" ? `M${x + 9.5} 0v40` : ""));
    const box = `0 0 ${pattern.length + 18} 40`;
    const path = `<path stroke="#000" d="${lines.join("")}"/>`;
    this.insertAdjacentHTML(
      "afterbegin",
      `<svg viewBox="${box}" shape-rendering="crispEdges">${path}</svg>`,
    );
  }
});

function showButtons() {
  const csv = document.querySelector("#csv");
  if (csv) csv.hidden = !document.querySelector("table");
}

const isBroken = (image) => image.complete && image.currentSrc && !image.naturalWidth;

async function show(address) {
  request.abort();
  request = new AbortController();
  const response = await fetch(address, { signal: request.signal });
  const page = new DOMParser().parseFromString(await response.text(), "text/html");
  const content = page.querySelector("main");
  if (!content) return;

  main.replaceChildren(...content.childNodes);
  document.title = page.title;
  history.replaceState(null, "", response.url);
  showButtons();
}

function saveTable() {
  const quote = (cell) => {
    const text = cell.textContent.trim().replaceAll('"', '""');
    return /^[=+@-]/.test(text) ? `"'${text}"` : `"${text}"`;
  };
  const rows = [...document.querySelectorAll("tr")];
  const lines = rows.map((row) => [...row.cells].slice(1).map(quote).join(","));
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob(["\ufeff", lines.join("\r\n")]));
  link.download = "products.csv";
  link.click();
}

async function scanBarcode() {
  const formats = ["ean_13", "ean_8", "upc_a", "itf"];
  const detector = new BarcodeDetector({ formats });
  const video = { facingMode: "environment" };
  const stream = await navigator.mediaDevices.getUserMedia({ video });
  const dialog = document.createElement("dialog");
  dialog.innerHTML =
    "<video autoplay muted playsinline></video>" +
    "<form method=dialog><button>Close</button></form>";
  document.body.append(dialog);
  dialog.firstChild.srcObject = stream;
  dialog.showModal();

  while (dialog.open) {
    const [found] = await detector.detect(dialog.firstChild).catch(() => []);
    if (found) {
      location.href = `/${found.rawValue}`;
      break;
    }
    await new Promise((resolve) => setTimeout(resolve, 150));
  }
  stream.getTracks().forEach((track) => track.stop());
  dialog.remove();
}

search.addEventListener("input", () => {
  clearTimeout(typing);
  const text = search.value.trim();
  if (text.length === 1 || text.length === 2) return;

  const address = text ? `/search?q=${encodeURIComponent(text)}` : "/";
  typing = setTimeout(() => show(address).catch(() => {}), 300);
});

document.addEventListener("click", (event) => {
  if (event.target.id === "csv") saveTable();
});

scan.addEventListener("click", () => {
  scanBarcode().catch((error) => alert(error.message));
});
const removeImage = ({ target }) => target.matches?.("img") && target.remove();
document.addEventListener("error", removeImage, true);
[...document.images].filter(isBroken).forEach((image) => image.remove());
scan.hidden = !("BarcodeDetector" in window && navigator.mediaDevices);
showButtons();
