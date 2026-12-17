import {MAX_SOURCE_BYTES} from "../engine/source-request.js";

function source(strings) {
  return String.raw(strings).trimStart() + "\n";
}

export const examples = [
  {
    id: "reading-notes",
    name: "Reading notes",
    description: "An article with a chapter, a local package, and display equations.",
    root: "main.tex",
    files: {
      "main.tex": source`
% Reading notes
\documentclass[11pt,a4paper]{article}
\usepackage{notation}

\title{Notes on the Gaussian Integral}
\author{A short derivation}
\date{}

\begin{document}
\maketitle

\begin{abstract}
We evaluate the Gaussian integral by symmetry
and a change to polar coordinates.
\end{abstract}

\section{Setup}
Let $I$ be the integral of the Gaussian function
over the real line:
\[
  I = \int_{-\infty}^{\infty} e^{-x^2}\,\dd{x}.
\]

\input{sections/derivation}
\end{document}`,
      "sections/derivation.tex": source`
\section{Change of coordinates}
Squaring the integral turns it into an integral
over the plane. In polar coordinates this gives
\[
  I^2 = \int_0^{2\pi}\!\int_0^\infty
    e^{-r^2}r\,\dd{r}\,\dd{\theta} = \pi.
\]
Taking the positive square root gives $I = \sqrt{\pi}$.`,
      "notation.sty": source`
\ProvidesPackage{notation}
\newcommand{\dd}[1]{\mathrm{d}#1}`,
    },
  },
  {
    id: "formula-sheet",
    name: "Formula sheet",
    description: "An aligned derivation, a matrix, and two pages of output.",
    root: "formulas.tex",
    files: {
      "formulas.tex": source`
\documentclass{article}
\begin{document}
\section{Series}
An aligned derivation of the geometric sum:
\begin{align*}
  S &= 1 + r + r^2 + \cdots \\
  rS &= r + r^2 + r^3 + \cdots \\
  S &= \frac{1}{1-r}, \qquad |r| < 1.
\end{align*}
\newpage
\section{Matrices}
The rotation matrix of angle $\theta$ is
\[
  R_\theta = \begin{pmatrix}
    \cos\theta & -\sin\theta \\
    \sin\theta & \cos\theta
  \end{pmatrix}.
\]
\end{document}`,
    },
  },
  {
    id: "blank-article",
    name: "Blank article",
    description: "A minimal document for your own text.",
    root: "main.tex",
    files: {
      "main.tex": source`
\documentclass{article}

\begin{document}
\section{Introduction}
Write here.
\end{document}`,
    },
  },
];

const storagePrefix = "latech.workbench.v1";
const folderPrefix = "folder-";
const maxProjectFiles = 1025;
export const sourceExtensions = /\.(?:tex|sty|cls|bib|ltx|def|cfg|clo|bst|txt|fd|dtx|ins)$/i;
const figureExtensions = /\.(?:png|jpe?g|pdf)$/i;

export function canonicalPath(input) {
  const path = input.trim().replaceAll("\\", "/");
  if (!path || /[:*?"<>|\u0000-\u001f]/.test(path) ||
      path.split("/").some(part => !part || part === "." || part === "..")) {
    throw new Error("Enter a relative path such as sections/results.tex.");
  }
  return path;
}

export function fileName(path) {
  return path.slice(path.lastIndexOf("/") + 1);
}

export function referenceSummary(source, {symbols, nodes}) {
  const labels = [];
  const inputs = [];
  let lines;
  for (const symbol of symbols) {
    const scope = symbol.scopeKind ?? nodes?.[symbol.scope]?.kind;
    if (scope !== "Document" && scope !== "Environment") continue;
    if (symbol.kind === "MacroReference" && /^\\(?:if\w*|includeonly|endinput)$/.test(symbol.name)) {
      return {source, labels: [], inputs: []};
    }
    if (symbol.kind === "LabelDefinition" && !symbol.name.includes("\\")) labels.push(symbol.name);
    if (symbol.kind !== "MacroReference" || !symbol.range || symbol.target !== null ||
        (symbol.name !== "\\input" && symbol.name !== "\\include")) continue;
    lines ??= source.split(/\r\n?|\n/);
    const {line, character} = symbol.range.end;
    const match = /^\s*\{([a-zA-Z0-9._/-]+)\}/.exec(lines[line]?.slice(character));
    if (match) inputs.push(match[1].replace(/^\.\//, ""));
  }
  return {source, labels, inputs};
}

export function includedPath(files, parent, input) {
  const directory = parent.slice(0, parent.lastIndexOf("/") + 1);
  const paths = new Set([input, directory + input, input + ".tex", directory + input + ".tex"]);
  const matches = [...paths].filter(path => files.has(path));
  if (matches.length === 1) return matches[0];
}

export function checkPathAvailable(files, path, current) {
  for (const existing of files.keys()) {
    if (existing === current) continue;
    if (existing === path) throw new Error("A file already uses this path.");
    if ((existing[path.length] === "/" && existing.startsWith(path)) ||
        (path[existing.length] === "/" && path.startsWith(existing))) {
      throw new Error("A file and a folder cannot use the same path.");
    }
  }
}

function stored(key) {
  try {
    return JSON.parse(localStorage.getItem(storagePrefix + "." + key));
  } catch {
    return null;
  }
}

export async function browserStore(collection, mode, action) {
  const db = await new Promise((resolve, reject) => {
    const request = indexedDB.open("latech.workbench." + collection, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(collection);
    request.onerror = () => reject(request.error);
    request.onsuccess = () => resolve(request.result);
  });
  try {
    return await new Promise((resolve, reject) => {
      const transaction = db.transaction(collection, mode);
      const request = action(transaction.objectStore(collection));
      transaction.oncomplete = () => resolve(request.result);
      transaction.onabort = () => reject(transaction.error ?? new Error("The browser canceled the storage operation."));
    });
  } catch (error) {
    if (error?.name === "QuotaExceededError") {
      throw new Error("Not enough browser storage. Forget an old copy or free space and try again.");
    }
    if (error?.name === "NotReadableError") {
      throw new Error("Could not read the selected files. Choose the original files again.");
    }
    throw error;
  } finally {
    db.close();
  }
}

function findRoot(files) {
  const candidates = [];
  for (const [path, text] of files) {
    if (!/\.(?:tex|ltx)$/i.test(path)) continue;
    const source = text.replace(/%.*/g, "");
    const main = /^main\.(tex|ltx)$/i.test(fileName(path));
    const document = /\\documentclass\b|\\begin\s*\{document\}/.test(source) ||
      (main && /\\(?:input|include)\b/.test(source));
    candidates.push({path, document, main, depth: path.split("/").length});
  }
  if (!candidates.length) throw new Error("Choose a folder containing a .tex or .ltx file.");
  candidates.sort((a, b) => b.document - a.document || a.depth - b.depth || b.main - a.main || a.path.localeCompare(b.path));
  return candidates[0].path;
}

export async function readProjectFolder(selected, profile, signal) {
  const folder = selected[0].webkitRelativePath.split("/")[0];
  if (!folder) throw new Error("This browser did not provide a folder path.");
  const inputs = new Map();
  for (const file of selected) {
    if (!file.webkitRelativePath.startsWith(folder + "/")) throw new Error("Choose one project folder.");
    if (!sourceExtensions.test(file.name) && !figureExtensions.test(file.name)) continue;
    const path = canonicalPath(file.webkitRelativePath.slice(folder.length + 1));
    if (path.split("/").some(part => part.startsWith("."))) continue;
    checkPathAvailable(inputs, path);
    inputs.set(path, file);
    if (inputs.size > maxProjectFiles + 1) throw new Error("A project can contain up to 1,025 files.");
  }
  const files = new Map();
  const figures = new Map();
  const decoder = new TextDecoder("utf-8", {fatal: true});
  let bytes = 0;
  function read(file) {
    signal.throwIfAborted();
    bytes += file.size;
    if (bytes > MAX_SOURCE_BYTES) throw new Error("Project files exceed the 64 MiB job limit.");
    return file.arrayBuffer();
  }
  for (const [path, file] of inputs) {
    if (figureExtensions.test(path)) continue;
    const data = await read(file);
    try {
      files.set(path, decoder.decode(data));
    } catch {
      throw new Error(path + " could not be read as UTF-8 text.");
    }
  }
  const root = findRoot(files);
  const output = root.replace(/\.[^.]+$/, ".pdf");
  for (const path of inputs.keys()) {
    if (path.replace(/\.pdf$/i, ".pdf") === output) inputs.delete(path);
  }
  if (inputs.size > maxProjectFiles) throw new Error("A project can contain up to 1,025 files.");
  for (const [path, file] of inputs) {
    if (!files.has(path)) figures.set(path, new Uint8Array(await read(file)));
  }
  signal.throwIfAborted();
  const names = new Set(savedFolders().map(entry => entry.name));
  let name = folder;
  for (let copy = 2; names.has(name); copy++) name = folder + " (" + copy + ")";
  const id = folderPrefix + crypto.randomUUID();
  if (figures.size) await browserStore("figures", "readwrite", store => store.add(figures, id));
  return {id, name, files, figures, root, active: root, tabs: [root], profile, searchRoots: ["."]};
}

export function savedFolders() {
  const prefix = storagePrefix + "." + folderPrefix;
  const folders = [];
  for (const key of Object.keys(localStorage)) {
    if (!key.startsWith(prefix)) continue;
    const id = key.slice(storagePrefix.length + 1);
    const saved = stored(id);
    if (saved?.name && Array.isArray(saved.files)) {
      folders.push({id, name: saved.name, description: saved.root});
    }
  }
  return folders;
}

export async function forgetFolder(id, figureCount = stored(id)?.figureCount) {
  if (figureCount) await browserStore("figures", "readwrite", store => store.delete(id));
  localStorage.removeItem(storagePrefix + "." + id);
  if (stored("active") === id) localStorage.removeItem(storagePrefix + ".active");
}

export async function openProject(id = stored("active")) {
  const folder = typeof id === "string" && id.startsWith(folderPrefix);
  const example = folder ? null : examples.find(example => example.id === id) ?? examples[0];
  id = example?.id ?? id;
  const saved = stored(id);
  let figures = new Map();
  let missingFigures = 0;
  if (folder && saved?.figureCount) {
    const storedFigures = await browserStore("figures", "readonly", store => store.get(id)).catch(() => undefined);
    if (storedFigures instanceof Map && storedFigures.size === saved.figureCount) {
      figures = storedFigures;
    } else {
      missingFigures = saved.figureCount;
      for (const path of saved.figurePaths ?? []) figures.set(canonicalPath(path), null);
    }
  }
  const files = new Map();
  if (saved && Array.isArray(saved.files)) {
    for (const entry of saved.files) {
      if (!Array.isArray(entry) || typeof entry[0] !== "string" || typeof entry[1] !== "string") continue;
      try {
        const path = canonicalPath(entry[0]);
        checkPathAvailable(files, path);
        checkPathAvailable(figures, path);
        files.set(path, entry[1]);
      } catch {
        // A stale or corrupted entry must not prevent the project from opening.
      }
    }
  }
  const hadFiles = files.size > 0;
  if (!hadFiles) {
    if (folder) throw new Error("No saved source files. Choose the folder again.");
    for (const [path, content] of Object.entries(example.files)) files.set(path, content);
  }
  const root = hadFiles && files.has(saved.root) ? saved.root :
    files.has(example?.root) ? example.root : files.keys().next().value;
  const active = hadFiles && files.has(saved.active) ? saved.active : root;
  const tabs = hadFiles && Array.isArray(saved.tabs) ? saved.tabs.filter(path => files.has(path)) : [];
  const profile = saved?.profile === "source-format" ? "source-format" : "article";
  return {
    id, name: example?.name ?? saved.name, files, figures, root, active, tabs: [...new Set([...tabs, active])],
    profile, missingFigures, searchRoots: folder ? ["."] : undefined,
  };
}

export function saveProject(project, creatingFolder = false) {
  try {
    const key = storagePrefix + "." + project.id;
    if (!creatingFolder && project.id.startsWith(folderPrefix) && localStorage.getItem(key) === null) return false;
    localStorage.setItem(key, JSON.stringify({
      name: project.name,
      figureCount: project.missingFigures || project.figures.size,
      figurePaths: [...project.figures.keys()],
      files: Array.from(project.files),
      root: project.root,
      active: project.active,
      tabs: project.tabs,
      profile: project.profile,
    }));
    localStorage.setItem(storagePrefix + ".active", JSON.stringify(project.id));
    return true;
  } catch {
    return false;
  }
}

export function fileTree(files) {
  const tree = {folders: new Map(), files: []};
  for (const path of files.keys()) {
    const parts = path.split("/");
    const name = parts.pop();
    let node = tree;
    for (const part of parts) {
      if (!node.folders.has(part)) node.folders.set(part, {folders: new Map(), files: []});
      node = node.folders.get(part);
    }
    node.files.push({name, path});
  }
  return tree;
}
