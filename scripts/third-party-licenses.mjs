// Écrit THIRD-PARTY-LICENSES.txt : les licences des bibliothèques et des polices livrées avec l'app.
// À relancer après un changement de dépendance : `npm run licenses`.
// Avec `--check`, n'écrit rien et échoue si le fichier n'est plus à jour.
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const outputPath = join(root, "THIRD-PARTY-LICENSES.txt");
const TARGETS = [
  "x86_64-unknown-linux-gnu",
  "x86_64-pc-windows-msvc",
  "aarch64-apple-darwin",
];

/** Licences compatibles avec l'AGPL-3.0, de la préférée à la moins préférée quand il y a le choix. */
const COMPATIBLE = [
  "MIT",
  "ISC",
  "BSD-3-Clause",
  "BSD-2-Clause",
  "Zlib",
  "Apache-2.0",
  "MPL-2.0",
  "Unicode-3.0",
  "CDLA-Permissive-2.0",
];

/** Ce qui permet de reconnaître le texte d'une licence. */
const SIGNATURES = {
  MIT: /Permission is hereby granted, free of charge/i,
  ISC: /Permission to use, copy, modify, and\/or distribute this software/i,
  "BSD-3-Clause": /Redistribution and use in source and binary[\s\S]*Neither the name/i,
  "BSD-2-Clause": /Redistribution and use in source and binary/i,
  Zlib: /This software is provided 'as-is'/i,
  "Apache-2.0": /Apache License\s+Version 2\.0/i,
  "MPL-2.0": /Mozilla Public License/i,
  "Unicode-3.0": /UNICODE LICENSE V3/i,
  "CDLA-Permissive-2.0": /Community Data License Agreement/i,
  Unlicense: /released into the public domain/i,
  "CC0-1.0": /CC0 1\.0/i,
  "BSL-1.0": /Boost Software License/i,
  "GPL-2.0-only": /GNU GENERAL PUBLIC LICENSE/i,
};

/** Paquets publiés sans leur licence, mais issus du même dépôt qu'un autre qui la contient. */
const SAME_LICENSE_AS = { "alloc-stdlib": "alloc-no-stdlib" };

/** Choix possibles de « (MIT OR Apache-2.0) AND Unicode-3.0 » : [[MIT, Apache-2.0], [Unicode-3.0]]. */
const parseExpression = (expression) =>
  (expression ?? "")
    .split(" AND ")
    .map((part) => part.replace(/[()]/g, "").split(/ OR |\s*\/\s*/));

/** La licence préférée parmi celles dont le paquet fournit le texte, sinon parmi toutes. */
function chooseLicense(name, options, files) {
  const usable = COMPATIBLE.filter((id) => options.includes(id));
  if (usable.length === 0) {
    throw new Error(`${name} : licence « ${options.join(" OR ")} » à vérifier avec l'AGPL-3.0`);
  }
  return usable.find((id) => files.some(({ text }) => SIGNATURES[id].test(text))) ?? usable[0];
}

const clean = (text) =>
  text
    .replace(/^\uFEFF/, "")
    .replace(/\r\n?/g, "\n")
    .replace(/[ \t]+$/gm, "")
    .replace(/^\n+|\n+$/g, "");

/** Fichiers de licence d'un paquet, avec leur texte. */
function licenseFiles(dir) {
  return readdirSync(dir, { withFileTypes: true })
    .flatMap((entry) => {
      const path = join(dir, entry.name);
      if (entry.isDirectory()) return entry.name === "LICENSES" ? licenseFiles(path) : [];
      const isLicense =
        dir.endsWith("LICENSES") || /^(un)?licen[cs]e|^copying|^copyright|^notice/i.test(entry.name);
      return isLicense ? [{ name: entry.name, text: clean(readFileSync(path, "utf8")) }] : [];
    })
    .sort((a, b) => (a.name < b.name ? -1 : 1));
}

function rustPackages() {
  const cargo = (...args) =>
    execFileSync("cargo", [...args, "--locked", "--manifest-path", "src-tauri/Cargo.toml"], {
      cwd: root,
      encoding: "utf8",
      maxBuffer: 1 << 28,
      stdio: ["ignore", "pipe", "inherit"],
    });
  const shipped = new Set(
    TARGETS.flatMap((target) =>
      cargo("tree", "-e", "normal", "--prefix", "none", "-f", "{p}", "--target", target)
        .split("\n")
        .map((line) => line.split(" ").slice(0, 2).join(" ")),
    ),
  );
  return JSON.parse(cargo("metadata", "--format-version", "1"))
    .packages.filter((p) => p.source && shipped.has(`${p.name} v${p.version}`))
    .map((p) => ({
      id: p.name,
      name: `${p.name} ${p.version}`,
      expression: p.license,
      authors: p.authors,
      url: `https://crates.io/crates/${p.name}/${p.version}`,
      dir: dirname(p.manifest_path),
    }));
}

function npmPackages() {
  const { packages } = JSON.parse(readFileSync(join(root, "package-lock.json"), "utf8"));
  return Object.entries(packages)
    .filter(([path, p]) => {
      if (!path || path.startsWith("node_modules/@types/")) return false;
      // Tailwind écrit une partie de notre CSS.
      return !p.dev || path === "node_modules/tailwindcss";
    })
    .map(([path, p]) => {
      const name = path.replace("node_modules/", "");
      return {
        id: name,
        name: `${name} ${p.version}`,
        expression: p.license,
        authors: [],
        url: `https://www.npmjs.com/package/${name}/v/${p.version}`,
        dir: join(root, path),
      };
    });
}

const packages = [...rustPackages(), ...npmPackages()].sort((a, b) =>
  a.name < b.name ? -1 : 1,
);

/** Texte de licence → paquets qu'il couvre. Un même texte n'est écrit qu'une fois. */
const covered = new Map();
const standardTexts = new Map();
const withoutText = [];

for (const p of packages) {
  const { dir } = packages.find((other) => other.id === (SAME_LICENSE_AS[p.id] ?? p.id));
  const files = licenseFiles(dir);
  const choices = parseExpression(p.expression);
  p.licenses = choices.map((options) => chooseLicense(p.name, options, files));
  // Seuls les textes des licences écartées sont retirés : tout le reste est peut-être à citer.
  const rejected = choices.flat().filter((id) => !p.licenses.includes(id));
  const matches = (ids, text) => ids.some((id) => SIGNATURES[id]?.test(text));
  const wanted = files.filter(
    ({ text }) => matches(p.licenses, text) || !matches(rejected, text),
  );
  for (const { text } of wanted) {
    covered.set(text, [...(covered.get(text) ?? []), p.name]);
  }
  for (const id of p.licenses) {
    const file = wanted.find(({ text }) => SIGNATURES[id].test(text));
    if (!file) withoutText.push({ ...p, id });
    // Le texte de ces licences est toujours le même, au contraire de la MIT et des BSD.
    else if (["Apache-2.0", "MPL-2.0"].includes(id) && file.text.length > 9000) {
      standardTexts.set(id, file.text);
    }
  }
}

const MIT_TEXT = `Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.`;
standardTexts.set("MIT", MIT_TEXT);

// Paquets publiés sans le texte de leur licence : leurs auteurs, puis le texte habituel.
for (const id of new Set(withoutText.map((p) => p.id))) {
  const group = withoutText.filter((p) => p.id === id);
  const text = standardTexts.get(id);
  if (!text) {
    throw new Error(`Texte ${id} introuvable pour ${group.map((p) => p.name).join(", ")}`);
  }
  const holders = group.map((p) => {
    // Sans leurs adresses e-mail.
    const authors = p.authors.map((a) => a.replace(/\s*<[^>]*>/, "").trim()).filter(Boolean);
    return `  ${p.name}: ${authors.join(", ") || "its authors"}`;
  });
  covered.set(
    `These packages are published under this license without a copy of its text.\nCopyright holders, as listed by each package:\n${holders.join("\n")}\n\n${text}`,
    group.map((p) => p.name),
  );
}

const rule = "=".repeat(80);
const section = (title, text) => `${rule}\n${title}\n${rule}\n\n${text}\n`;
/** Liste de noms coupée à 80 colonnes. */
const wrap = (names) =>
  names
    .join(", ")
    .replace(/(.{1,78})(?:\s|$)/g, "$1\n")
    .trimEnd();

const webScrobbler = readFileSync(join(root, "src-tauri/src/song_names.rs"), "utf8")
  .split("\n")
  .filter((line) => line.startsWith("//!"))
  .map((line) => line.replace(/^\/\/! ?/, ""));
const notice = webScrobbler.slice(webScrobbler.findIndex((line) => line.startsWith("Copyright")));
if (!notice[0]?.startsWith("Copyright")) throw new Error("Licence de Web Scrobbler introuvable");

const output = `THIRD-PARTY LICENSES

Your music sucks is free software, under the license in the LICENSE file.
It includes the libraries and fonts below, under their own licenses.

When a package offers several licenses, the one used here is shown. The source
code of each package, including those under the Mozilla Public License 2.0, is
available free of charge at the address next to its name.

The app also contains the Rust standard library (MIT OR Apache-2.0,
https://github.com/rust-lang/rust). The AppImage contains system libraries from
Ubuntu, such as GTK and WebKitGTK, whose licenses and source code are available
at https://packages.ubuntu.com.

yt-dlp (Unlicense) and QuickJS (MIT) are separate programs, downloaded from their
own releases when they are needed. They are not included in the app.

${section(
  "PACKAGES",
  packages.map((p) => `${p.name}\n  ${p.licenses.join(" AND ")} - ${p.url}`).join("\n"),
)}
${section(
  "SONG TITLE RULES (src-tauri/src/song_names.rs)",
  `Adapted from https://github.com/web-scrobbler/web-scrobbler and\nhttps://github.com/web-scrobbler/metadata-filter\n\n${clean(notice.join("\n"))}`,
)}
${section(
  "MICROSOFT EDGE WEBVIEW2 LOADER (Windows only)",
  clean(readFileSync(join(root, "scripts/licenses/webview2-sdk.txt"), "utf8")),
)}
${section("FONTS: HACK AND MONA SANS", clean(readFileSync(join(root, "src/assets/fonts/LICENSE.md"), "utf8")))}
${[...covered].map(([text, names]) => section(wrap(names), text)).join("\n")}`;

if (process.argv.includes("--check")) {
  const current = existsSync(outputPath) ? clean(readFileSync(outputPath, "utf8")) : "";
  if (current !== clean(output)) {
    console.error("THIRD-PARTY-LICENSES.txt n'est plus à jour : lancer « npm run licenses ».");
    process.exit(1);
  }
} else {
  writeFileSync(outputPath, output);
  console.log(
    `THIRD-PARTY-LICENSES.txt : ${packages.length} paquets, ${covered.size} textes, ${withoutText.length} sans texte fourni`,
  );
}
