import {MAX_SOURCE_BYTES, workbench} from "../engine/source-request.js";

export const examples = workbench("examples");

const storagePrefix = "latech.workbench.v1";
const folderPrefix = "folder-";
const maxProjectFiles = 1025;
const readBatch = 64;
export const sourceExtensions = /\.(?:tex|sty|cls|bib|ltx|def|cfg|clo|bst|txt|fd|dtx|ins)$/i;
const figureExtensions = /\.(?:png|jpe?g|pdf)$/i;

export function canonicalPath(path) {
  return workbench("canonical", {path});
}

export function fileName(path) {
  return path.slice(path.lastIndexOf("/") + 1);
}

export function projectPaths(...groups) {
  const paths = groups.flatMap(group => [...group]);
  return {
    add(path) {
      workbench("add", {path, paths});
      paths.push(path);
    },
  };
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

export async function readProjectFolder(selected, profile, signal) {
  const folder = selected[0].webkitRelativePath.split("/")[0];
  if (!folder) throw new Error("This browser did not provide a folder path.");
  const inputs = new Map();
  const paths = projectPaths();
  for (const file of selected) {
    if (!file.webkitRelativePath.startsWith(folder + "/")) throw new Error("Choose one project folder.");
    if (!sourceExtensions.test(file.name) && !figureExtensions.test(file.name)) continue;
    const path = canonicalPath(file.webkitRelativePath.slice(folder.length + 1));
    if (path.split("/").some(part => part.startsWith("."))) continue;
    paths.add(path);
    inputs.set(path, file);
    if (inputs.size > maxProjectFiles + 1) throw new Error("A project can contain up to 1,025 files.");
  }
  const files = new Map();
  const figures = new Map();
  const decoder = new TextDecoder("utf-8", {fatal: true});
  let bytes = 0;
  // Bound outstanding reads while preserving the original file order.
  async function read(entries, store) {
    for (const [, file] of entries) bytes += file.size;
    if (bytes > MAX_SOURCE_BYTES) throw new Error("Project files exceed the 64 MiB job limit.");
    for (let start = 0; start < entries.length; start += readBatch) {
      signal.throwIfAborted();
      const batch = entries.slice(start, start + readBatch);
      const contents = await Promise.all(batch.map(([, file]) => file.arrayBuffer()));
      batch.forEach(([path], index) => store(path, contents[index]));
    }
  }
  await read([...inputs].filter(([path]) => !figureExtensions.test(path)), (path, data) => {
    try {
      files.set(path, decoder.decode(data));
    } catch {
      throw new Error(path + " could not be read as UTF-8 text.");
    }
  });
  const root = workbench("root", {files:Object.fromEntries(files)});
  const output = root.replace(/\.[^.]+$/, ".pdf");
  for (const path of inputs.keys()) {
    if (path.replace(/\.pdf$/i, ".pdf") === output) inputs.delete(path);
  }
  if (inputs.size > maxProjectFiles) throw new Error("A project can contain up to 1,025 files.");
  await read([...inputs].filter(([path]) => !files.has(path)), (path, data) => figures.set(path, new Uint8Array(data)));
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
    const paths = projectPaths(figures.keys());
    for (const entry of saved.files) {
      if (!Array.isArray(entry) || typeof entry[0] !== "string" || typeof entry[1] !== "string") continue;
      try {
        const path = canonicalPath(entry[0]);
        paths.add(path);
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
