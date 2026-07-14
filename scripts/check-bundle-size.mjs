import { readdir, stat } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const assetDir = fileURLToPath(new URL("../dist/assets/", import.meta.url));
const maxBytes = 500 * 1024;
const files = (await readdir(assetDir)).filter((name) => name.endsWith(".js"));

if (files.length === 0) {
  throw new Error("Bundle budget check found no JavaScript assets.");
}

const sizes = await Promise.all(
  files.map(async (name) => ({ name, bytes: (await stat(join(assetDir, name))).size })),
);
const oversized = sizes.filter(({ bytes }) => bytes > maxBytes);

if (oversized.length > 0) {
  const details = oversized.map(({ name, bytes }) => `${name}: ${Math.ceil(bytes / 1024)} KiB`).join(", ");
  throw new Error(`JavaScript bundle budget exceeded (${maxBytes / 1024} KiB): ${details}`);
}

const largest = sizes.sort((a, b) => b.bytes - a.bytes)[0];
console.log(`Bundle budget passed: largest JavaScript chunk is ${Math.ceil(largest.bytes / 1024)} KiB.`);
