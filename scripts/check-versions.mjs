#!/usr/bin/env node
// Fails if the app version differs between Cargo.toml (workspace), apps/desktop/package.json
// and apps/desktop/src-tauri/tauri.conf.json. With --tag <ref> (or GITHUB_REF_NAME for tag
// builds) it also requires the tag to equal `v<version>`.
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (p) => readFileSync(join(root, p), "utf8");

const cargo = read("Cargo.toml");
const section = cargo.match(/\[workspace\.package\]([\s\S]*?)(?:\n\[|$)/);
const cargoVersion = section?.[1].match(/^\s*version\s*=\s*"([^"]+)"/m)?.[1];

const versions = {
  "Cargo.toml [workspace.package]": cargoVersion,
  "apps/desktop/package.json": JSON.parse(read("apps/desktop/package.json")).version,
  "apps/desktop/src-tauri/tauri.conf.json": JSON.parse(
    read("apps/desktop/src-tauri/tauri.conf.json"),
  ).version,
};

let ok = true;
for (const [file, v] of Object.entries(versions)) console.log(`${file}: ${v ?? "(missing)"}`);
const distinct = new Set(Object.values(versions));
if (distinct.has(undefined) || distinct.size !== 1) {
  console.error("error: versions are missing or do not match");
  ok = false;
}

const argTag = process.argv.indexOf("--tag");
let tag = argTag > -1 ? process.argv[argTag + 1] : undefined;
if (!tag && process.env.GITHUB_REF_TYPE === "tag") tag = process.env.GITHUB_REF_NAME;
if (tag) {
  const expected = `v${cargoVersion}`;
  console.log(`tag: ${tag} (expected ${expected})`);
  if (tag !== expected) {
    console.error(`error: tag ${tag} does not match version ${expected}`);
    ok = false;
  }
}

process.exit(ok ? 0 : 1);
