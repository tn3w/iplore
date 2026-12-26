// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import { element, isNumeric, nameOf, path } from "./dom.js";

const GATHERING_MS = 900;
const CENTER_GRAINS = 11000;
const SMALL_CENTER_GRAINS = 900;
const NODE_GRAINS = 260;
const GRAINS_PER_PIXEL = 0.32;
const WIDE = 640;

const calm = matchMedia("(prefers-reduced-motion: reduce)");
const dark = matchMedia("(prefers-color-scheme: dark)");

function generator(seed) {
  let state = [...seed].reduce((hash, letter) =>
    Math.imul(hash ^ letter.charCodeAt(0), 16777619), 2166136261) >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed);
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
}

function sphere({ x, y, radius, kind }, count, random) {
  const grains = [];
  while (grains.length < count) {
    const angle = random() * Math.PI * 2;
    const distance = Math.sqrt(random());
    const across = Math.cos(angle) * distance;
    const down = Math.sin(angle) * distance;
    const shade = (across * 0.55 + down * 0.8 + 1) / 2;
    if (random() > 0.06 + shade ** 2.2) continue;
    grains.push({ x: x + across * radius, y: y + down * radius, kind });
  }
  return grains;
}

function thread(from, to, turn, random) {
  const start = from.x + from.radius * 0.9;
  const length = Math.round((to.x - start) * GRAINS_PER_PIXEL);
  return Array.from({ length }, () => {
    const along = random();
    const x = start + (to.x - start) * along;
    const turned = Math.min(1, (x - start) / (turn - start));
    const bend = turned * turned * (3 - 2 * turned);
    return {
      x: x + (random() - 0.5) * 1.5,
      y: from.y + (to.y - from.y) * bend + (random() - 0.5) * 1.5,
      kind: to.kind,
    };
  });
}

function arrangeCenters(centers, width, height) {
  if (centers.length > 1) {
    const radius = Math.min(height / centers.length / 3, width >= WIDE ? 34 : 16);
    const x = width * (width >= WIDE ? 0.22 : 0.32);
    const step = height / centers.length;
    return centers.map(({ kind }, index) => (
      { x, y: step * (index + 0.5), radius, kind }));
  }
  const isWide = width >= WIDE;
  const radius = Math.min(height * 0.44, width * (isWide ? 0.17 : 0.23));
  const x = isWide ? radius + 8 : radius * 0.35;
  return [{ x, y: height / 2, radius, kind: centers[0].kind }];
}

function arrange(entries, width, height, isShared) {
  const isWide = width >= WIDE;
  const spread = isWide ? [0.42, 0.7] : [0.36];
  const columns = isShared ? [isWide ? 0.5 : 0.6] : spread;
  const step = height / entries.length;
  return entries.map(({ link }, index) => ({
    x: width * columns[index % columns.length],
    y: step * (index + 0.5),
    radius: isWide ? 13 : 10,
    kind: link.kind,
    room: width * (isShared ? 0.4 : isWide ? 0.27 : 0.6) - 24,
  }));
}

export function drawMap(centers, entries) {
  const isShared = centers.length > 1;
  const canvas = element("canvas");
  canvas.setAttribute("aria-hidden", "true");
  const labels = entries.map(({ relation, link }) => element("li", {},
    element("a", { href: path(link) },
      element("small", { textContent: relation }),
      element("span", {
        className: isNumeric(link) ? "mono" : "",
        textContent: nameOf(link),
      }))));
  const names = isShared ? centers.map((link) => element("li", { className: "center" },
    element("a", { href: path(link) },
      element("span", { textContent: nameOf(link) })))) : [];
  const list = element("ul", {}, names, labels);
  const figure = element("nav", { className: "map", label: "Connections" }, canvas, list);

  let grains = [];
  let frame = 0;

  function measure() {
    const { width, height } = figure.getBoundingClientRect();
    if (!width) return;
    const scale = Math.min(devicePixelRatio || 1, 2);
    canvas.width = width * scale;
    canvas.height = height * scale;
    const random = generator(centers.map(({ id }) => id).join());
    const nodes = arrange(entries, width, height, isShared);
    const middles = arrangeCenters(centers, width, height);
    const centerGrains = isShared ? SMALL_CENTER_GRAINS : CENTER_GRAINS;

    grains = [
      ...nodes.flatMap((node, index) => (entries[index].from ?? [0]).flatMap((center) =>
        thread(middles[center], node, nodes[0].x, random))),
      ...nodes.flatMap((node) => sphere(node, NODE_GRAINS, random)),
      ...middles.flatMap((middle) => sphere(middle, centerGrains, random)),
    ].map((grain) => ({
      ...grain,
      fromX: random() * width,
      fromY: random() * height,
      delay: random() * 0.35,
      size: 0.8 + random() * 0.7,
    }));
    names.forEach((label, index) => {
      const { x, y, radius } = middles[index];
      label.style.translate = `0 calc(${y}px - 50%)`;
      label.style.width = `${x - radius - 10}px`;
    });
    labels.forEach((label, index) => {
      const { x, y, radius: size, room } = nodes[index];
      label.style.translate = `${x + size + 8}px calc(${y}px - 50%)`;
      label.style.maxWidth = `${room}px`;
    });
  }

  function paint(progress) {
    const context = canvas.getContext("2d");
    const scale = canvas.width / figure.clientWidth;
    const styles = getComputedStyle(document.documentElement);
    context.setTransform(scale, 0, 0, scale, 0, 0);
    context.clearRect(0, 0, canvas.width, canvas.height);

    const kinds = Map.groupBy(grains, (grain) => grain.kind);
    for (const [kind, same] of kinds) {
      context.fillStyle = styles.getPropertyValue(`--${kind}`);
      for (const { x, y, fromX, fromY, delay, size } of same) {
        const time = Math.min(1, Math.max(0, (progress - delay) / 0.65));
        const eased = 1 - (1 - time) ** 4;
        context.fillRect(
          fromX + (x - fromX) * eased, fromY + (y - fromY) * eased, size, size);
      }
    }
  }

  function gather(started) {
    const progress = Math.min(1, (performance.now() - started) / GATHERING_MS);
    paint(progress);
    if (progress < 1) frame = requestAnimationFrame(() => gather(started));
  }

  const repaint = () => paint(1);
  let isFirst = true;
  const observer = new ResizeObserver(() => {
    if (!figure.isConnected) return stop();
    cancelAnimationFrame(frame);
    measure();
    if (isFirst && !calm.matches) gather(performance.now());
    else repaint();
    isFirst = false;
  });
  const stop = () => {
    cancelAnimationFrame(frame);
    observer.disconnect();
    dark.removeEventListener("change", repaint);
    removeEventListener("darkreader", repaint);
  };
  dark.addEventListener("change", repaint);
  addEventListener("darkreader", repaint);
  const rows = Math.max(entries.length, centers.length * 1.5);
  figure.style.setProperty("--rows", rows);
  observer.observe(figure);
  return { figure, stop };
}
