// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import { readFileSync, writeFileSync } from "node:fs";

const base64 = readFileSync("dist/iplore.wasm", "base64");
writeFileSync("dist/wasm.js", `export default "${base64}";\n`);
