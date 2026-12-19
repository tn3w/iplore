import { ask, dot, element, nameOf, path } from "./dom.js";
import { splitThings } from "./tools.js";

const DELAY_MS = 120;
const PART_OF_LIST = /^as\d+$|[.:].*\w/i;
const EXAMPLES = "Address, network, ASN, domain, link, name";
const SHORT_EXAMPLES = "IP, domain, name";
const phone = matchMedia("(max-width: 700px)");

export const batchAddress = (things) =>
  `/batch?q=${encodeURIComponent(things.join())}`;

export function listedWords(text) {
  const words = text.split(/[\s,]+/).filter(Boolean);
  const isList = words.length > 1 && words.every((word) => PART_OF_LIST.test(word));
  return isList ? words : null;
}

export const resolve = (text) => ask(`/api/resolve?${new URLSearchParams({ q: text })}`);

async function suggest(text, signal) {
  const query = new URLSearchParams({ q: text });
  const response = await fetch(`/api/search?${query}`, { signal });
  const found = response.ok ? await response.json() : [];
  const known = await resolve(text).catch(() => null);
  const others = found.filter((link) => !known || path(link) !== path(known));
  const named = found.find((link) => known && path(link) === path(known));
  return known ? [named ?? known, ...others] : found;
}

function option(link, index) {
  const { kind, id, country, note } = link;
  const detail = kind === "asn" ? `AS${id}` : [note, country].filter(Boolean).join(", ");
  const node = element("li", { id: `suggestion-${index}`, role: "option" },
    dot(kind),
    element("span", { className: "name", textContent: nameOf(link) }),
    element("small", { textContent: detail }));
  node.dataset.path = path(link);
  return node;
}

export function startSearch(open, fail) {
  const form = document.querySelector("#search");
  const input = form.querySelector("input");
  const list = form.querySelector("ul");
  let pending = new AbortController();
  let timer = 0;
  let active = -1;

  function close() {
    clearTimeout(timer);
    pending.abort();
    list.hidden = true;
    active = -1;
    input.setAttribute("aria-expanded", "false");
    input.removeAttribute("aria-activedescendant");
  }

  function choose(index) {
    const options = [...list.children];
    active = (index + options.length + 1) % (options.length + 1);
    if (active === options.length) active = -1;
    options.forEach((node, position) =>
      node.setAttribute("aria-selected", position === active));
    if (active < 0) return input.removeAttribute("aria-activedescendant");
    input.setAttribute("aria-activedescendant", options[active].id);
    options[active].scrollIntoView({ block: "nearest" });
  }

  function show(links) {
    list.replaceChildren(...links.map(option));
    list.hidden = !list.children.length;
    input.setAttribute("aria-expanded", String(!list.hidden));
    choose(-1);
  }

  async function refresh() {
    pending.abort();
    pending = new AbortController();
    const { signal } = pending;
    try {
      const links = await suggest(input.value, signal);
      if (!signal.aborted) show(links);
    } catch (error) {
      if (error.name !== "AbortError") show([]);
    }
  }

  function go(target) {
    close();
    input.value = "";
    input.blur();
    open(target);
  }

  async function submit() {
    const text = input.value.trim();
    if (!text) return;
    if (active >= 0) return go(list.children[active].dataset.path);
    const listed = listedWords(text);
    if (listed) return go(batchAddress(listed));
    const known = await resolve(text).catch(() => null);
    if (known) return go(path(known));
    if (text.includes(",")) return go(batchAddress(splitThings(text)));
    fail(`Nothing found for “${text}”`);
  }

  const showExamples = () => {
    input.placeholder = phone.matches ? SHORT_EXAMPLES : EXAMPLES;
  };
  showExamples();
  phone.addEventListener("change", showExamples);
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    submit();
  });
  input.addEventListener("input", () => {
    clearTimeout(timer);
    if (input.value.trim().length < 2) return close();
    timer = setTimeout(refresh, DELAY_MS);
  });
  input.addEventListener("paste", (event) => {
    const text = event.clipboardData.getData("text");
    if (!/[\r\n]/.test(text.trim())) return;
    event.preventDefault();
    input.value = splitThings(text).join(", ");
  });
  input.addEventListener("keydown", (event) => {
    if (event.key === "Escape") close();
    if (list.hidden || !["ArrowDown", "ArrowUp"].includes(event.key)) return;
    event.preventDefault();
    choose(active + (event.key === "ArrowDown" ? 1 : -1));
  });
  input.addEventListener("blur", close);
  list.addEventListener("pointerdown", (event) => event.preventDefault());
  list.addEventListener("click", ({ target }) =>
    go(target.closest("li").dataset.path));
  document.addEventListener("keydown", (event) => {
    if (event.key !== "/" || event.target.matches("input, textarea")) return;
    event.preventDefault();
    input.focus();
  });
}
