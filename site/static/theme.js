// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

const root = document.documentElement;

const useOwnDarkTheme = () => {
  if (root.dataset.darkreaderScheme !== "dark") return;
  const lock = Object.assign(document.createElement("meta"), { name: "darkreader-lock" });
  observer.disconnect();
  document.head.append(lock);
  document.querySelector("#dark").media = "all";
  dispatchEvent(new Event("darkreader"));
};

const observer = new MutationObserver(useOwnDarkTheme);
observer.observe(root, { attributeFilter: ["data-darkreader-scheme"] });
useOwnDarkTheme();
