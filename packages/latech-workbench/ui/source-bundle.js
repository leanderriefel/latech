import {MAX_RETAINED_FORMAT_BYTES, MAX_SOURCE_BYTES, retainedFormatCharge} from "../engine/source-request.js";
import {canonicalPath, fileName} from "./project.js";

const manifestName = "latech-source.json";
const maxManifestBytes = 1024 * 1024;
const maxResources = 1024;
const options = [
  "searchRoots", "fontMap", "encodings", "unicodeMap", "backend", "psHeaders", "eps", "managedOutputs", "maxTokens", "clock", "paper",
];
const manifestFields = new Set(["version", "name", "format", "files", "binaryFiles", ...options]);

function isRecord(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function checkedPath(value, name) {
  if (typeof value !== "string") throw new Error(name + " must be a relative file path.");
  try {
    return canonicalPath(value);
  } catch {
    throw new Error(name + " must be relative to the bundle.");
  }
}

function managedOutputPaths(value) {
  if (value === undefined) return new Set();
  if (!Array.isArray(value) || value.length > maxResources) {
    throw new Error("managedOutputs must be an array of up to 1024 virtual paths.");
  }
  const paths = new Set();
  for (const path of value) {
    if (typeof path !== "string" || path.includes("\0")) {
      throw new Error("Each managed output must be a virtual path.");
    }
    // Match MemoryFiles' path normalization so grants and journal paths agree.
    const parts = [];
    for (const part of path.replaceAll("\\", "/").split("/")) {
      if (!part || part === ".") continue;
      if (part === "..") {
        if (!parts.length) throw new Error("A managed output cannot escape the virtual project.");
        parts.pop();
      } else {
        parts.push(part);
      }
    }
    if (!parts.length) throw new Error("Each managed output needs a filename.");
    paths.add(parts.join("/"));
  }
  return paths;
}

function filesByPath(selected, folder) {
  const files = new Map();
  for (const file of selected) {
    const relative = folder ? file.webkitRelativePath.split("/").slice(1).join("/") : file.name;
    const path = checkedPath(relative, file.name);
    if (files.has(path)) throw new Error("More than one selected file is named " + path + ".");
    files.set(path, file);
  }
  return files;
}

function resourceMappings(mapping, label, files, claimed) {
  if (mapping === undefined) return [];
  if (!isRecord(mapping)) throw new Error(label + " must map virtual paths to selected files.");
  return Object.entries(mapping).map(([virtual, relative]) => {
    const virtualPath = checkedPath(virtual, label + " path");
    const path = checkedPath(relative, virtualPath);
    const file = files.get(path);
    if (!file) throw new Error("Bundle file " + path + " is missing.");
    if (claimed.has(virtualPath)) throw new Error("More than one bundle resource uses " + virtualPath + ".");
    claimed.add(virtualPath);
    return [virtualPath, file];
  });
}

function bindings(manifest, key, resources) {
  const value = manifest[key];
  if (value === undefined) return undefined;
  if (!isRecord(value)) throw new Error(key + " must map names to virtual resource paths.");
  return Object.fromEntries(Object.entries(value).map(([name, path]) => {
    const target = checkedPath(path, key + " binding " + name);
    if (!resources.has(target)) throw new Error(key + " binding " + name + " refers to missing resource " + target + ".");
    return [name, target];
  }));
}

async function readManifest(file) {
  if (file.size > maxManifestBytes) throw new Error(manifestName + " exceeds 1 MiB.");
  let value;
  try {
    const decoder = new TextDecoder("utf-8", {fatal: true});
    value = JSON.parse(decoder.decode(await file.arrayBuffer()));
  } catch {
    throw new Error(manifestName + " must be valid UTF-8 JSON.");
  }
  if (!isRecord(value) || value.version !== 1) throw new Error(manifestName + " must be a version 1 object.");
  for (const key of Object.keys(value)) {
    if (!manifestFields.has(key)) throw new Error("Unknown manifest field " + key + ".");
  }
  if (value.name !== undefined && (typeof value.name !== "string" || !value.name.trim())) {
    throw new Error("name must be a nonempty string.");
  }
  if (value.backend !== undefined && value.backend !== "native" && value.backend !== "dvips") {
    throw new Error("backend must be native or dvips.");
  }
  if (value.eps !== undefined && value.backend !== "dvips") throw new Error("eps requires the dvips backend.");
  return value;
}

export async function readSourceBundle(selected, folder) {
  const files = filesByPath(selected, folder);
  const manifestFile = files.get(manifestName);
  if (!manifestFile) throw new Error("Choose a bundle containing " + manifestName + " at its root.");
  const manifest = await readManifest(manifestFile);
  const formatPath = checkedPath(manifest.format, "format");
  if (!formatPath.toLowerCase().endsWith(".ltf")) throw new Error("The format must be a saved .ltf file.");
  const formatFile = files.get(formatPath);
  if (!formatFile || formatFile.size === 0) throw new Error("The saved format " + formatPath + " is missing or empty.");
  if (formatFile.size > MAX_RETAINED_FORMAT_BYTES) throw new Error("The retained format exceeds 96 MiB.");

  const claimed = new Set();
  const text = resourceMappings(manifest.files, "files", files, claimed);
  const binary = resourceMappings(manifest.binaryFiles, "binaryFiles", files, claimed);
  if (claimed.size > maxResources) throw new Error("A source bundle can contain up to 1024 virtual resources.");
  const formatCharge = retainedFormatCharge(formatFile.size);
  let resourceBytes = 0;
  for (const [, file] of [...text, ...binary]) resourceBytes += file.size;
  const jobBytes = formatCharge + resourceBytes;
  if (jobBytes > MAX_SOURCE_BYTES) throw new Error("Format and bundle resources exceed the 64 MiB job limit.");

  const settings = Object.fromEntries(options.filter(key => manifest[key] !== undefined).map(key => [key, manifest[key]]));
  const managedOutputs = managedOutputPaths(manifest.managedOutputs);
  if (manifest.managedOutputs !== undefined) settings.managedOutputs = Array.from(managedOutputs);
  for (const key of ["fontMap", "encodings", "unicodeMap", "psHeaders", "eps"]) {
    if (settings[key] !== undefined) settings[key] = bindings(manifest, key, claimed);
  }
  const loaded = new Map();
  function bytes(file) {
    if (!loaded.has(file)) {
      loaded.set(file, file.arrayBuffer().then(buffer => new Uint8Array(buffer)));
    }
    return loaded.get(file);
  }
  async function contents(entries) {
    return Object.fromEntries(await Promise.all(entries.map(async ([path, file]) => [path, await bytes(file)])));
  }
  const formatInput = formatCharge === 0
    ? Promise.resolve({path: formatPath, file: formatFile})
    : bytes(formatFile).then(data => ({path: formatPath, bytes: data}));
  const [format, textFiles, binaryFiles] = await Promise.all([formatInput, contents(text), contents(binary)]);
  return {
    name: manifest.name?.trim() ?? fileName(formatPath),
    resourceCount: claimed.size,
    byteLength: formatFile.size + resourceBytes,
    jobBytes,
    format,
    files: textFiles,
    binaryFiles,
    managedOutputs,
    settings,
  };
}

function canRetain(bundle, project, path) {
  return bundle.managedOutputs.has(path) && !project.files.has(path) && path !== bundle.format.path &&
    !Object.hasOwn(bundle.files, path) && !Object.hasOwn(bundle.binaryFiles, path);
}

export function sourceJob(bundle, project, journal = new Map()) {
  const {root, files} = project;
  const text = new Map(Object.entries(bundle.files));
  for (const [path, source] of files) {
    if (text.has(path) || Object.hasOwn(bundle.binaryFiles, path)) {
      throw new Error("Project file " + path + " also appears in the source-format bundle.");
    }
    if (path !== root) text.set(path, source);
  }
  for (const [path, source] of journal) {
    if (canRetain(bundle, project, path)) text.set(path, source);
  }
  return {
    ...bundle.settings,
    format: bundle.format,
    path: root,
    source: files.get(root),
    files: Object.fromEntries(text),
    binaryFiles: bundle.binaryFiles,
  };
}

function fitsSourceJob(bundle, project, files) {
  if (bundle.resourceCount + project.files.size - 1 + files.size > maxResources) return false;
  let bytes = bundle.jobBytes;
  for (const text of [...project.files.values(), ...files.values()]) {
    if (text.length > MAX_SOURCE_BYTES - bytes) return false;
    bytes += new Blob([text]).size;
    if (bytes > MAX_SOURCE_BYTES) return false;
  }
  return true;
}

export function nextSourceJournal(bundle, project, previous, generatedFiles = []) {
  const files = new Map(Array.from(previous).filter(([path]) => canRetain(bundle, project, path)));
  let changed = false;
  for (const {path, text} of generatedFiles) {
    if (!canRetain(bundle, project, path)) continue;
    if (files.get(path) !== text) changed = true;
    files.set(path, text);
  }
  if (changed && !fitsSourceJob(bundle, project, files)) {
    return {files: previous, changed: false, limited: true};
  }
  return {files, changed, limited: false};
}
