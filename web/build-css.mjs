// Builds style.css for the Rust web app from the same src/app/globals.css the Next.js app uses, so tokens,
// components and utilities are identical. Tailwind scans only the Rust sources (class names live in the views).
import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import postcss from "postcss";
import tailwind from "@tailwindcss/postcss";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../..");
const from = path.join(root, "src/app/globals.css");
let css = readFileSync(from, "utf8");
if (!css.includes('@import "tailwindcss";')) throw new Error("globals.css no longer starts with @import \"tailwindcss\"");
css = css.replace('@import "tailwindcss";', `@import "tailwindcss" source(none);\n@source "${path.join(here, "src")}";`);
// next/font self-hosts Instrument Sans and sets --font-instrument; do the same here.
css += `
@font-face { font-family: "Instrument Sans"; font-style: normal; font-display: swap; font-weight: 400 700;
  src: url("/instrument/instrument-sans-latin-ext-wght-normal.woff2") format("woff2");
  unicode-range: U+0100-02BA, U+02BD-02C5, U+02C7-02CC, U+02CE-02D7, U+02DD-02FF, U+0304, U+0308, U+0329, U+1D00-1DBF, U+1E00-1E9F, U+1EF2-1EFF, U+2020, U+20A0-20AB, U+20AD-20C0, U+2113, U+2C60-2C7F, U+A720-A7FF; }
@font-face { font-family: "Instrument Sans"; font-style: normal; font-display: swap; font-weight: 400 700;
  src: url("/instrument/instrument-sans-latin-wght-normal.woff2") format("woff2");
  unicode-range: U+0000-00FF, U+0131, U+0152-0153, U+02BB-02BC, U+02C6, U+02DA, U+02DC, U+0304, U+0308, U+0329, U+2000-206F, U+20AC, U+2122, U+2191, U+2193, U+2212, U+2215, U+FEFF, U+FFFD; }
:root { --font-instrument: "Instrument Sans"; }
`;
const out = await postcss([tailwind({ base: here })]).process(css, { from });
writeFileSync(path.join(here, "style.css"), out.css);
console.log(`style.css: ${(out.css.length / 1024).toFixed(0)} KB`);
