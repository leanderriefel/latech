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

export function checkPathAvailable(files, path, current) {
  for (const existing of files.keys()) {
    if (existing === current) continue;
    if (existing === path) throw new Error("A file already uses this path.");
    if (existing.startsWith(path + "/") || path.startsWith(existing + "/")) {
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

export function activeExample() {
  const current = stored("active");
  return examples.find(example => example.id === current) ?? examples[0];
}

export function openProject(example) {
  const saved = stored(example.id);
  const files = new Map();
  if (saved && Array.isArray(saved.files)) {
    for (const entry of saved.files) {
      if (!Array.isArray(entry) || typeof entry[0] !== "string" || typeof entry[1] !== "string") continue;
      try {
        const path = canonicalPath(entry[0]);
        checkPathAvailable(files, path);
        files.set(path, entry[1]);
      } catch {
        // A stale or corrupted entry must not prevent the project from opening.
      }
    }
  }
  const hadFiles = files.size > 0;
  if (!hadFiles) {
    for (const [path, content] of Object.entries(example.files)) files.set(path, content);
  }
  const root = hadFiles && files.has(saved.root) ? saved.root :
    files.has(example.root) ? example.root : files.keys().next().value;
  const active = hadFiles && files.has(saved.active) ? saved.active : root;
  const tabs = hadFiles && Array.isArray(saved.tabs) ? saved.tabs.filter(path => files.has(path)) : [];
  const profile = saved?.profile === "source-format" ? "source-format" : "article";
  return {id: example.id, name: example.name, files, root, active, tabs: [...new Set([...tabs, active])], profile};
}

export function saveProject(project) {
  try {
    localStorage.setItem(storagePrefix + "." + project.id, JSON.stringify({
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
