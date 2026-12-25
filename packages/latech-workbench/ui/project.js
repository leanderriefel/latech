import {REFERENCE_BATCH, rootHint, workbench} from "../engine/source-request.js";

export const examples = workbench("examples");

const storagePrefix = "latech.workbench.v1";
const folderPrefix = "folder-";

export function canonicalPath(path) {
  return workbench("canonical", {path});
}

export function fileName(path) {
  return path.slice(path.lastIndexOf("/") + 1);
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

async function readFiles(selected, entries, store, signal) {
  for (let start = 0; start < entries.length; start += REFERENCE_BATCH) {
    signal?.throwIfAborted();
    const batch = entries.slice(start, start + REFERENCE_BATCH);
    const contents = await Promise.all(batch.map(({index}) => selected[index].arrayBuffer()));
    signal?.throwIfAborted();
    batch.forEach(({path}, index) => store(path, contents[index]));
  }
}

const decoder = new TextDecoder("utf-8", {fatal:true});
function decode(path, data) {
  try { return decoder.decode(data); }
  catch { throw new Error(path + " could not be read as UTF-8 text."); }
}

export async function readSources(selected, folder, project) {
  const plan = workbench("paths", {
    paths:[...project.files.keys(), ...project.figures.keys()],
    selected:selected.map(file => folder ? file.webkitRelativePath : file.name),
    sourcesOnly:folder, sizes:selected.map(file => file.size),
  });
  const files = new Map();
  await readFiles(selected, plan.files, (path, data) => files.set(path, decode(path, data)));
  return {files, first:plan.first};
}

export async function readProjectFolder(selected, profile, signal) {
  const folder = selected[0].webkitRelativePath.split("/")[0];
  if (!folder) throw new Error("This browser did not provide a folder path.");
  const plan = workbench("paths", {
    folder, selected:selected.map(file => file.webkitRelativePath), sizes:selected.map(file => file.size),
  });
  const hints = Object.create(null);
  const files = new Map();
  const figures = new Map();
  await readFiles(selected, plan.files, (path, data) => {
    files.set(path, decode(path, data));
    hints[path] = rootHint(data);
  }, signal);
  const {name, root, figures:assets} = workbench("folder", {
    name:folder, names:savedFolders().map(entry => entry.name),
    files:hints, figures:plan.figures, bytes:plan.bytes,
  });
  await readFiles(selected, assets, (path, data) => figures.set(path, new Uint8Array(data)), signal);
  signal.throwIfAborted();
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
  // Pass only the path and position of valid records. Source text stays in browser storage.
  const entries = Array.isArray(saved?.files) ? saved.files : [];
  const {files:recovered, root, active, tabs, profile} = workbench("restore", {
    folder, figures:[...figures.keys()], exampleRoot:example?.root,
    entries:entries.map(entry => Array.isArray(entry) && typeof entry[0] === "string" &&
      typeof entry[1] === "string" ? entry[0] : null),
    root:saved?.root, active:saved?.active, tabs:saved?.tabs, profile:saved?.profile,
  });
  const files = new Map(recovered.length ? recovered.map(({path,index}) => [path,entries[index][1]]) :
    Object.entries(example.files));
  return {
    id, name:example?.name ?? saved.name, files, figures, root, active, tabs,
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
