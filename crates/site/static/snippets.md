# Snippets

The address, country or provider of your visitor in a few lines. No key, no library.

## IP address

```html
<span id="ip"></span>
<script type="module">
  const answer = await fetch("https://ip.tn3w.dev/ip");
  document.querySelector("#ip").textContent = await answer.text();
</script>
```

## Country

In the language of the visitor.

```html
<span id="country"></span>
<script type="module">
  const answer = await fetch("https://ip.tn3w.dev/country");
  const code = (await answer.text()).trim();
  const names = new Intl.DisplayNames(navigator.language, { type: "region" });
  document.querySelector("#country").textContent = code ? names.of(code) : "unknown";
</script>
```

## Flag

```html
<span id="flag"></span>
<script type="module">
  const answer = await fetch("https://ip.tn3w.dev/country");
  const letters = [...(await answer.text()).trim()];
  const flag = letters.map((letter) =>
    String.fromCodePoint(letter.charCodeAt() + 127397));
  document.querySelector("#flag").textContent = flag.join("");
</script>
```

## Country in a form

Chooses it in advance, the visitor can still change it.

```html
<select id="country" name="country">
  <option value="">Choose a country</option>
  <option value="DE">Germany</option>
  <option value="FR">France</option>
  <option value="US">United States</option>
</select>
<script type="module">
  const answer = await fetch("https://ip.tn3w.dev/country");
  const code = (await answer.text()).trim();
  const list = document.querySelector("#country");
  if (!list.value && list.querySelector(`[value="${code}"]`)) list.value = code;
</script>
```

## Phone prefix

```html
<input id="phone" type="tel">
<script type="module">
  const answer = await fetch("https://ip.tn3w.dev/lookup?fields=place.country");
  const { place } = await answer.json();
  const input = document.querySelector("#phone");
  input.value ||= place?.country?.calling_code ?? "";
</script>
```

## Currency

```html
<span id="currency"></span>
<script type="module">
  const answer = await fetch("https://ip.tn3w.dev/lookup?fields=place.country");
  const { place } = await answer.json();
  document.querySelector("#currency").textContent = place?.country?.currency ?? "EUR";
</script>
```

## City and provider

`data-ip` takes any field of [/lookup](https://ip.tn3w.dev/lookup), with one request for all.

```html
<p>
  <b data-ip="place.city.name"></b>, <b data-ip="place.country.name"></b>,
  <b data-ip="network.operator.company"></b>
</p>
<script type="module">
  const answer = await fetch("https://ip.tn3w.dev/lookup");
  const facts = await answer.json();
  for (const node of document.querySelectorAll("[data-ip]")) {
    const parts = node.dataset.ip.split(".");
    node.textContent = parts.reduce((fact, part) => fact?.[part], facts) ?? "unknown";
  }
</script>
```

## Only in the EU

```html
<p id="notice" hidden>Prices include VAT.</p>
<script type="module">
  const answer = await fetch("https://ip.tn3w.dev/lookup?fields=place.country");
  const { place } = await answer.json();
  document.querySelector("#notice").hidden = !place?.country?.eu;
</script>
```

## VPN, proxy or Tor

A hint for the visitor. To block somebody, ask on your server.

```html
<p id="hidden" hidden>You use a VPN, a proxy or Tor.</p>
<script type="module">
  const answer = await fetch("https://ip.tn3w.dev/lookup?fields=abuse.anonymizer");
  const { abuse } = await answer.json();
  document.querySelector("#hidden").hidden = !abuse?.anonymizer;
</script>
```

## Ask once per visit

Keeps the answer until the tab is closed.

```html
<script type="module">
  async function visitor() {
    const kept = sessionStorage.getItem("visitor");
    if (kept) return JSON.parse(kept);
    const answer = await fetch("https://ip.tn3w.dev/lookup");
    if (!answer.ok) return {};
    const facts = await answer.json();
    sessionStorage.setItem("visitor", JSON.stringify(facts));
    return facts;
  }

  const { place } = await visitor();
  console.log(place?.country?.name);
</script>
```

## React

```jsx
import { useEffect, useState } from "react";

export function Country() {
  const [facts, setFacts] = useState(null);
  useEffect(() => {
    fetch("https://ip.tn3w.dev/lookup")
      .then((answer) => answer.json())
      .then(setFacts, () => {});
  }, []);
  return <span>{facts?.place?.country?.name}</span>;
}
```

## Without JavaScript

A picture, with all options of the [badges](https://ip.tn3w.dev/badges?q=me).

```html
<img src="https://ip.tn3w.dev/badge/me.svg?show=company,country" alt="Your IP address">
```
