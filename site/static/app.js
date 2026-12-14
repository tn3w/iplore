const form = document.querySelector("#form");
const query = document.querySelector("#query");
const own = document.querySelector("#own");
const results = document.querySelector("#results");

const element = (tag, properties = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), properties);
  node.append(...children);
  return node;
};

const join = (...parts) => [...new Set(parts.filter(Boolean))].join(", ");

const flag = (code) =>
  String.fromCodePoint(...[...code].map((letter) => 0x1f1a5 + letter.charCodeAt(0)));

function rows({ place, network, abuse, ptr }) {
  const country = place?.country;
  const operator = network?.operator;
  const map = place?.lat != null &&
    `https://www.openstreetmap.org/?mlat=${place.lat}&mlon=${place.lon}`;
  const accuracy = place?.accuracy != null && join(
    `±${place.accuracy} km`,
    place.confidence != null && `${place.confidence}% confidence`,
  );

  return [
    ["Hostname", ptr?.join(", ")],
    ["Location", join(
      place?.city?.name,
      place?.region?.name,
      country?.code && `${flag(country.code)} ${country.name}`,
    ), map],
    ["Accuracy", accuracy],
    ["Network", network?.asn && join(`AS${network.asn}`, operator?.company),
      network?.asn && `https://bgp.tools/as/${network.asn}`],
    ["Category", join(operator?.category, abuse?.user_type)],
    ["Service", join(abuse?.service, abuse?.provider)],
    ["Risk", abuse?.risk ?? network?.risk],
    ["Threat", abuse?.threat],
    ["Flags", abuse?.flags?.join(", ")],
    ["Abuse contact", operator?.abuse_email],
  ].filter(([, value]) => value != null && value !== "" && value !== false);
}

function row([label, value, link]) {
  const content = link
    ? element("a", { href: link, target: "_blank", textContent: value })
    : String(value);
  return [element("dt", { textContent: label }), element("dd", {}, content)];
}

async function card(address, expanded) {
  const response = await fetch(`/lookup/${encodeURIComponent(address)}`);
  if (!response.ok) {
    const title = element("h2", { textContent: address });
    const message = element("p", { textContent: await response.text() });
    return element("article", { className: "error" }, title, message);
  }
  const answer = await response.json();

  const json = JSON.stringify(answer, null, 2);
  const copy = element("button", { type: "button", textContent: "Copy JSON" });
  copy.onclick = async () => {
    await navigator.clipboard.writeText(json);
    copy.textContent = "Copied";
  };

  const fields = rows(answer);
  const details = fields.length
    ? element("dl", {}, ...fields.flatMap(row))
    : element("p", { className: "muted", textContent: "Reserved or unknown address." });
  const raw = element("details", { open: expanded },
    element("summary", { textContent: "JSON" }), element("pre", { textContent: json }));
  const header = element("header", {}, element("h2", { textContent: address }), copy);
  return element("article", {}, header, details, raw);
}

async function lookup(text) {
  const addresses = text.split(/[\s,]+/).filter(Boolean);
  const search = addresses.map(encodeURIComponent).join(",");
  history.replaceState(null, "", search ? `?q=${search}` : location.pathname);

  const single = addresses.length === 1;
  const cards = addresses.map((address) => card(address, single));
  results.replaceChildren(...await Promise.all(cards));
}

async function showOwnAddress() {
  const response = await fetch("/ip");
  own.textContent = (await response.text()).trim();
  own.hidden = false;
}

function ask(address) {
  query.value = address;
  form.requestSubmit();
}

form.onsubmit = (event) => {
  event.preventDefault();
  lookup(query.value);
};

document.querySelector("#examples").onclick = ({ target }) => {
  if (target.tagName === "BUTTON") ask(target.textContent);
};
own.onclick = () => ask(own.textContent);

query.value = new URLSearchParams(location.search).get("q") ?? "";
if (query.value) lookup(query.value);
showOwnAddress();
