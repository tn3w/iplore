// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import { ask, element } from "./dom.js";

const GAP = 6;
const LEAVING_MS = 150;

let glossary = {};
let shown = null;
let timer = 0;
const tip = element("div", { id: "tip", role: "tooltip", hidden: true });

export async function loadHints() {
  glossary = await ask("/glossary.json").catch(() => ({}));
}

export function explain(group, id) {
  const texts = glossary[group] ?? {};
  return Object.hasOwn(texts, id) ? texts[id] : "";
}

export function withHint(node, text) {
  if (!text) return node;
  node.classList.add("hint");
  node.dataset.hint = text;
  node.setAttribute("aria-description", text);
  return node;
}

export function hinted(label, text) {
  if (!text) return label;
  return withHint(element("button", { type: "button", textContent: label }), text);
}

function hide() {
  clearTimeout(timer);
  shown?.removeAttribute("aria-describedby");
  shown = null;
  tip.hidden = true;
}

function show(target) {
  if (target === shown) return clearTimeout(timer);
  hide();
  shown = target;
  tip.textContent = target.dataset.hint;
  tip.hidden = false;
  target.setAttribute("aria-describedby", "tip");

  const label = target.getBoundingClientRect();
  const { width, height } = tip.getBoundingClientRect();
  const widest = document.documentElement.clientWidth - width - GAP;
  const isBelow = label.bottom + height + GAP < innerHeight;
  const top = isBelow ? label.bottom : label.top - height;
  tip.style.left = `${Math.max(GAP, Math.min(label.left, widest)) + scrollX}px`;
  tip.style.top = `${top + scrollY}px`;
}

const hintAt = ({ target }) => target.closest?.("[data-hint]");

export function startHints() {
  document.body.append(tip);
  document.addEventListener("pointerover", (event) => {
    if (event.target === tip) return clearTimeout(timer);
    const target = hintAt(event);
    if (target && event.pointerType !== "touch") show(target);
  });
  document.addEventListener("pointerout", (event) => {
    const isLeaving = event.target === tip || hintAt(event);
    if (!isLeaving || event.pointerType === "touch") return;
    clearTimeout(timer);
    timer = setTimeout(hide, LEAVING_MS);
  });
  document.addEventListener("focusin", (event) => {
    const target = hintAt(event);
    if (target?.matches(":focus-visible")) show(target);
    else hide();
  });
  document.addEventListener("click", (event) => {
    const target = hintAt(event);
    if (target?.matches("button")) show(target);
    else if (event.target !== tip) hide();
  });
  document.addEventListener("keydown", ({ key }) => key === "Escape" && hide());
}
