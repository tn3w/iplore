import { element, nameOf, outside, path } from "./dom.js";

const LIBRARY = {
  src: "https://cdn.jsdelivr.net/npm/maplibre-gl@5.24.2/dist/maplibre-gl.js",
  integrity: "sha384-X6kbdejl82fAIaiA17OIV7LfhWyT6rQvwuUjE6h1+vcrMM+DMjVkzy6lgHDrNksF",
  crossOrigin: "anonymous",
};
const TILES = "https://tiles.openfreemap.org";
const NEAR = 4;
const CLOSEST = 9;
const PATTERN = 128;
const BALL = 96;
const EARTH_KM = 6371;

const dark = matchMedia("(prefers-color-scheme: dark)");
let library;

const loadLibrary = () => library ??= new Promise((resolve, reject) => {
  document.head.append(Object.assign(document.createElement("script"), {
    ...LIBRARY, onload: () => resolve(window.maplibregl), onerror: reject,
  }));
});

const color = (name) =>
  getComputedStyle(document.documentElement).getPropertyValue(`--${name}`).trim();

function drawGrains(size, name, count, place) {
  const canvas = element("canvas", { width: size, height: size });
  const context = canvas.getContext("2d");
  context.fillStyle = color(name);
  for (let grain = 0; grain < count; grain += 1) {
    const [x, y] = place();
    context.fillRect(x, y, 1.6, 1.6);
  }
  return context.getImageData(0, 0, size, size);
}

const anywhere = () => [Math.random() * PATTERN, Math.random() * PATTERN];

function inBall() {
  const angle = Math.random() * Math.PI * 2;
  const distance = Math.sqrt(Math.random());
  const [across, down] = [Math.cos(angle) * distance, Math.sin(angle) * distance];
  const shade = (across * 0.55 + down * 0.8 + 1) / 2;
  if (Math.random() > 0.12 + shade ** 1.6) return inBall();
  return [(across + 1) * (BALL / 2 - 1), (down + 1) * (BALL / 2 - 1)];
}

const IMAGES = {
  water: () => drawGrains(PATTERN, "asn", 420, anywhere),
  wood: () => drawGrains(PATTERN, "domain", 260, anywhere),
  area: () => drawGrains(PATTERN, "city", 900, anywhere),
  ball: () => drawGrains(BALL, "city", 3600, inBall),
};

function label(id, classes, size, more = {}) {
  return {
    id, type: "symbol", source: "world", "source-layer": "place",
    filter: ["in", ["get", "class"], ["literal", classes]],
    layout: {
      "text-field": ["coalesce", ["get", "name:en"], ["get", "name"]],
      "text-font": ["Noto Sans Regular"], "text-size": size, "text-max-width": 7,
    },
    paint: {
      "text-color": color("ink"), "text-halo-color": color("paper"),
      "text-halo-width": 1.5,
    },
    ...more,
  };
}

function worldStyle(data) {
  const world = (id, type, layer, paint, more = {}) =>
    ({ id, type, source: "world", "source-layer": layer, paint, ...more });
  const roads = ["in", ["get", "class"],
    ["literal", ["motorway", "trunk", "primary"]]];
  return {
    version: 8,
    glyphs: `${TILES}/fonts/{fontstack}/{range}.pbf`,
    sources: {
      world: { type: "vector", url: `${TILES}/planet` },
      areas: { type: "geojson", data: data.areas },
      points: { type: "geojson", data: data.points },
    },
    layers: [
      world("wood", "fill", "landcover", { "fill-pattern": "wood", "fill-opacity": 0.5 },
        { filter: ["==", ["get", "class"], "wood"] }),
      world("water", "fill", "water", { "fill-color": color("line"),
        "fill-opacity": 0.45 }),
      world("grains", "fill", "water", { "fill-pattern": "water", "fill-opacity": 0.6 }),
      world("roads", "line", "transportation", { "line-color": color("line"),
        "line-width": ["interpolate", ["linear"], ["zoom"], 6, 0.5, 14, 4] },
      { filter: roads, minzoom: 6 }),
      world("streets", "line", "transportation", { "line-color": color("line"),
        "line-width": 0.8 }, { filter: ["!", roads], minzoom: 12 }),
      world("regions", "line", "boundary", { "line-color": color("muted"),
        "line-width": 0.5, "line-dasharray": [3, 3] },
      { filter: ["all", ["==", ["get", "admin_level"], 4],
        ["!=", ["get", "maritime"], 1]], minzoom: 4 }),
      world("borders", "line", "boundary", { "line-color": color("ink"),
        "line-width": 0.8, "line-opacity": 0.7 },
      { filter: ["all", ["==", ["get", "admin_level"], 2],
        ["!=", ["get", "maritime"], 1]] }),
      { id: "areas", type: "fill", source: "areas",
        paint: { "fill-pattern": "area", "fill-opacity": 0.55 } },
      label("towns", ["town", "village", "suburb"], 12, { minzoom: 9 }),
      label("cities", ["city"], 14, { minzoom: 4 }),
      label("countries", ["country"], 13, { maxzoom: 7 }),
      { id: "points", type: "symbol", source: "points", layout: {
        "icon-image": "ball", "icon-size": ["get", "size"],
        "icon-allow-overlap": true, "icon-ignore-placement": true } },
    ],
  };
}

function circle({ at: [longitude, latitude], accuracy }) {
  const radius = (accuracy / EARTH_KM) * (180 / Math.PI);
  const ring = Array.from({ length: 65 }, (_, step) => {
    const angle = (step / 64) * Math.PI * 2;
    const across = radius / Math.cos((latitude * Math.PI) / 180);
    return [longitude + Math.cos(angle) * across, latitude + Math.sin(angle) * radius];
  });
  return { type: "Feature", geometry: { type: "Polygon", coordinates: [ring] } };
}

function features(points) {
  const most = Math.max(...points.map(({ link }) => link?.count ?? 0));
  const balls = points.map(({ at, link }, index) => {
    const share = most ? Math.sqrt((link?.count ?? 0) / most) : 0.4;
    return { type: "Feature", properties: { index, size: 0.18 + share * 0.5 },
      geometry: { type: "Point", coordinates: at } };
  });
  const collection = (found) => ({ type: "FeatureCollection", features: found });
  return {
    points: collection(balls.reverse()),
    areas: collection(points.filter(({ accuracy }) => accuracy).map(circle)),
  };
}

function view(points) {
  const [first] = points;
  if (points.length === 1) {
    const zoom = first.accuracy ? 11.5 - Math.log2(first.accuracy) : CLOSEST;
    return { center: first.at, zoom: Math.min(CLOSEST, Math.max(NEAR, zoom)) };
  }
  const [longitudes, latitudes] = [0, 1].map((axis) => points.map(({ at }) => at[axis]));
  const bounds = [[Math.min(...longitudes), Math.min(...latitudes)],
    [Math.max(...longitudes), Math.max(...latitudes)]];
  return { bounds, fitBoundsOptions: { padding: 48, maxZoom: CLOSEST } };
}

async function start(container, points, open) {
  const maplibre = await loadLibrary();
  if (!container.isConnected) return () => {};
  const data = features(points);
  const map = new maplibre.Map({
    container, ...view(points), style: worldStyle(data), attributionControl: false,
    scrollZoom: false, dragRotate: false, pitchWithRotate: false, minZoom: 0.5,
    dragPan: matchMedia("(pointer: fine)").matches, renderWorldCopies: true,
  });
  map.touchZoomRotate.disableRotation();
  map.on("styleimagemissing", ({ id }) => {
    if (IMAGES[id]) map.addImage(id, IMAGES[id](), { pixelRatio: 2 });
  });

  const linkAt = ({ features: [found] }) => points[found.properties.index].link;
  map.on("mousemove", "points", (event) => {
    const link = linkAt(event);
    container.title = link ? nameOf(link) : "";
    map.getCanvas().style.cursor = link ? "pointer" : "";
  });
  map.on("mouseleave", "points", () => {
    container.title = "";
    map.getCanvas().style.cursor = "";
  });
  map.on("click", "points", (event) => {
    const link = linkAt(event);
    if (link) open(path(link));
  });

  const repaint = () => map.setStyle(worldStyle(data), { diff: false });
  dark.addEventListener("change", repaint);
  addEventListener("darkreader", repaint);
  const buttons = [["+", "Zoom in", () => map.zoomIn()],
    ["−", "Zoom out", () => map.zoomOut()]];
  container.after(element("div", { className: "zoom" }, buttons.map(
    ([textContent, name, onclick]) =>
      element("button", { type: "button", textContent, label: name, onclick }))));
  return () => {
    dark.removeEventListener("change", repaint);
    removeEventListener("darkreader", repaint);
    map.remove();
  };
}

export function placeMap(points, open) {
  const container = element("div", { className: "world", role: "region",
    label: "Map of the locations listed here" });
  const figure = element("figure", { className: "place-map" }, container,
    element("figcaption", {}, outside("OpenFreeMap", "https://openfreemap.org/"), " © ",
      outside("OpenMapTiles", "https://www.openmaptiles.org/"), " Data from ",
      outside("OpenStreetMap", "https://www.openstreetmap.org/copyright")));
  let started;
  const seen = new IntersectionObserver(([{ isIntersecting }]) => {
    if (!isIntersecting) return;
    seen.disconnect();
    started = start(container, points, open);
    started.catch(() => figure.remove());
  }, { rootMargin: "300px" });
  seen.observe(figure);
  const stop = () => {
    seen.disconnect();
    started?.then((end) => end(), () => {});
  };
  return { figure, stop };
}
