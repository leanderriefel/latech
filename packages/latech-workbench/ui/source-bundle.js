import {
  MAX_RETAINED_FORMAT_BYTES, MAX_SOURCE_BYTES, checkCaptureFields, checkSourcePasses, retainedFormatCharge,
} from "../engine/source-request.js";
import {browserStore, canonicalPath, fileName} from "./project.js";

const manifestName = "latech-source.json";
const maxManifestBytes = 1024 * 1024;
const maxResources = 1024;
const maxManagedOutputs = 256;
const options = [
  "searchRoots", "fontMap", "encodings", "unicodeMap", "backend", "psHeaders", "eps", "dvipsMaps", "managedOutputs",
  "rerun", "maxPasses", "bibtex", "maxTokens", "clock", "paper",
];
const manifestFields = new Set(["version", "name", "format", "initialization", "files", "binaryFiles", ...options]);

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
  if (!Array.isArray(value) || value.length > maxManagedOutputs) {
    throw new Error("managedOutputs must be an array of up to 256 virtual paths.");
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
    return [virtualPath, file, path];
  });
}

function bindings(manifest, key, resources) {
  const value = manifest[key];
  if (value === undefined) return undefined;
  if (!isRecord(value)) throw new Error(key + " must map names to virtual resource paths.");
  const entries = Object.entries(value);
  if (entries.length > 256) throw new Error(key + " exceeds the 256 binding limit.");
  return Object.fromEntries(entries.map(([name, path]) => {
    if (!name) throw new Error(key + " binding names must be nonempty.");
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
  if (Object.hasOwn(value, "format") === Object.hasOwn(value, "initialization")) {
    throw new Error("Specify exactly one of format or initialization in " + manifestName + ".");
  }
  if (value.name !== undefined && (typeof value.name !== "string" || !value.name.trim())) {
    throw new Error("name must be a nonempty string.");
  }
  if (value.backend !== undefined && value.backend !== "native" && value.backend !== "dvips") {
    throw new Error("backend must be native or dvips.");
  }
  if (value.eps !== undefined && value.backend !== "dvips") throw new Error("eps requires the dvips backend.");
  checkSourcePasses(value);
  return value;
}

export async function readSourceBundle(selected, folder, makeFormat) {
  return parseBundle(filesByPath(selected, folder), makeFormat);
}

function resources(manifest, files) {
  const claimed = new Set();
  const text = resourceMappings(manifest.files, "files", files, claimed);
  const binary = resourceMappings(manifest.binaryFiles, "binaryFiles", files, claimed);
  if (claimed.size > maxResources) throw new Error("A source bundle can contain up to 1024 virtual resources.");
  const entries = [...text, ...binary];
  const inputs = new Map(entries.map(([, file, path]) => [path, file]));
  const resourceBytes = entries.reduce((sum, [, file]) => sum + file.size, 0);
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
  async function read() {
    const [files, binaryFiles] = await Promise.all([contents(text), contents(binary)]);
    return {files, binaryFiles};
  }
  return {claimed, inputs, resourceBytes, read, bytes};
}

async function buildFormat(init, files, outputPath, makeFormat) {
  if (!makeFormat) throw new Error("A saved bundle must contain a captured .ltf file.");
  const sourcePath = checkedPath(init.source, "initialization.source");
  const source = files.get(sourcePath);
  if (!source?.size) throw new Error("Initialization file " + sourcePath + " is missing or empty.");
  const path = init.path === undefined ? sourcePath : checkedPath(init.path, "initialization.path");
  const dependencies = resources(init, files);
  if (dependencies.claimed.has(path) || dependencies.claimed.has(outputPath) || path === outputPath) {
    throw new Error("Initialization source, resources and output must use distinct virtual paths.");
  }
  if (source.size + dependencies.resourceBytes > MAX_SOURCE_BYTES) {
    throw new Error("Initialization inputs exceed the 64 MiB job limit.");
  }
  const request = {...init, path, outputPath};
  for (const key of ["searchRoots", "managedOutputs"]) {
    if (init[key] === undefined) continue;
    if (!Array.isArray(init[key])) throw new Error("initialization." + key + " must be an array of paths.");
    if (key === "managedOutputs" && init[key].length > maxManagedOutputs) {
      throw new Error("initialization.managedOutputs must be an array of up to 256 virtual paths.");
    }
    request[key] = init[key].map(value => checkedPath(value, "initialization." + key));
  }
  const [buffer, inputs] = await Promise.all([source.arrayBuffer(), dependencies.read()]);
  return makeFormat({...request, source: new Uint8Array(buffer), ...inputs});
}

async function parseBundle(files, makeFormat) {
  let manifestFile = files.get(manifestName);
  if (!manifestFile) throw new Error("Choose a bundle containing " + manifestName + " at its root.");
  const {initialization, ...manifest} = await readManifest(manifestFile);
  if (initialization !== undefined) {
    checkCaptureFields(initialization);
    manifest.format = initialization.outputPath === undefined ? "kernel.ltf" : initialization.outputPath;
  }
  const formatPath = checkedPath(manifest.format, "format");
  if (!formatPath.toLowerCase().endsWith(".ltf")) throw new Error("The format path must end in .ltf.");
  const {claimed, inputs, resourceBytes, read, bytes} = resources(manifest, files);
  if (resourceBytes > MAX_SOURCE_BYTES) throw new Error("Bundle resources exceed the 64 MiB job limit.");
  const settings = Object.fromEntries(options.filter(key => manifest[key] !== undefined).map(key => [key, manifest[key]]));
  const managedOutputs = managedOutputPaths(manifest.managedOutputs);
  if (manifest.managedOutputs !== undefined) settings.managedOutputs = Array.from(managedOutputs);
  for (const key of ["fontMap", "encodings", "unicodeMap", "psHeaders", "eps"]) {
    if (settings[key] !== undefined) settings[key] = bindings(manifest, key, claimed);
  }
  if (manifest.dvipsMaps !== undefined) {
    if (!Array.isArray(manifest.dvipsMaps) || manifest.dvipsMaps.length > 16) {
      throw new Error("dvipsMaps must be an array of up to 16 virtual map paths.");
    }
    settings.dvipsMaps = manifest.dvipsMaps.map((path) => {
      const target = checkedPath(path, "dvipsMaps entry");
      if (!claimed.has(target)) {
        throw new Error("dvipsMaps entry refers to missing resource " + target + ".");
      }
      return target;
    });
  }

  let formatFile = files.get(formatPath);
  let captured;
  if (initialization) {
    if (inputs.has(formatPath) || claimed.has(formatPath) || inputs.has(manifestName)) {
      throw new Error("PDF resources must be separate from the manifest and captured format.");
    }
    manifestFile = new Blob([JSON.stringify(manifest)], {type: "application/json"});
    if (manifestFile.size > maxManifestBytes) throw new Error(manifestName + " exceeds 1 MiB.");
    captured = await buildFormat(initialization, files, formatPath, makeFormat);
    formatFile = new Blob([captured.bytes]);
  }
  if (!formatFile?.size) throw new Error("The saved format " + formatPath + " is missing or empty.");
  if (formatFile.size > MAX_RETAINED_FORMAT_BYTES) throw new Error("The retained format exceeds 96 MiB.");
  const formatCharge = retainedFormatCharge(formatFile.size);
  const jobBytes = formatCharge + resourceBytes;
  if (jobBytes > MAX_SOURCE_BYTES) throw new Error("Format and bundle resources exceed the 64 MiB job limit.");
  inputs.set(manifestName, manifestFile);
  inputs.set(formatPath, formatFile);
  const formatInput = formatCharge === 0 ? undefined : captured?.bytes ?? bytes(formatFile);
  const [data, contents] = await Promise.all([formatInput, read()]);
  const format = data ? {path: formatPath, bytes: data} : {path: formatPath, file: formatFile};
  return {
    name: manifest.name?.trim() ?? fileName(formatPath),
    resourceCount: claimed.size,
    byteLength: formatFile.size + resourceBytes,
    jobBytes,
    inputs,
    format,
    ...contents,
    managedOutputs,
    settings,
  };
}

export async function savedBundles() {
  const keys = await browserStore("bundles", "readonly", store => store.getAllKeys());
  return keys.reverse().map(key => {
    const [saved, name, bytes] = Array.isArray(key) ? key : [];
    const label = typeof name === "string" && Number.isSafeInteger(saved) && Number.isSafeInteger(bytes)
      ? name + " · " + (bytes / 1048576).toFixed(1) + " MiB · " + new Date(saved).toLocaleString()
      : "Invalid saved bundle";
    return {key, label};
  });
}

export async function saveBundle(bundle) {
  const key = [Date.now(), bundle.name, bundle.byteLength, crypto.randomUUID()];
  const inputs = new Map();
  for (const [path, file] of bundle.inputs) inputs.set(path, file.slice());
  await browserStore("bundles", "readwrite", store => store.add(inputs, key));
}

export function forgetBundle(key) {
  return browserStore("bundles", "readwrite", store => store.delete(key));
}

export async function reopenBundle(key) {
  const inputs = await browserStore("bundles", "readonly", store => store.get(key));
  if (inputs === undefined) throw new Error("This saved copy is gone. Choose the original files again.");
  if (!(inputs instanceof Map) || inputs.size > maxResources + 2) throw new Error("Invalid saved bundle.");
  for (const [path, blob] of inputs) {
    if (checkedPath(path, "Saved file") !== path || !(blob instanceof Blob)) {
      throw new Error("Invalid saved bundle file.");
    }
  }
  const bundle = await parseBundle(inputs);
  if (bundle.name !== key[1] || bundle.byteLength !== key[2] || bundle.inputs.size !== inputs.size) {
    throw new Error("The saved bundle is incomplete or damaged. Choose the original files again.");
  }
  return bundle;
}

function canRetain(bundle, project, path) {
  return bundle.managedOutputs.has(path) && !project.files.has(path) && !project.figures?.has(path) && path !== bundle.format.path &&
    !Object.hasOwn(bundle.files, path) && !Object.hasOwn(bundle.binaryFiles, path);
}

export function sourcePassMode({rerun, maxPasses, bibtex}) {
  if (bibtex) return "bibtex";
  return rerun || maxPasses !== undefined ? "auto" : "single";
}

export function sourceJob(bundle, project, journal = new Map(), mode = sourcePassMode(bundle.settings)) {
  if (project.missingFigures) throw new Error("Saved figures are unavailable. Download your edits and open the original folder again.");
  const {root, files, figures = new Map()} = project;
  const text = new Map(Object.entries(bundle.files));
  for (const path of [...files.keys(), ...figures.keys()]) {
    if (text.has(path) || Object.hasOwn(bundle.binaryFiles, path) || path === bundle.format.path) {
      throw new Error("Project file " + path + " also appears in the source-format bundle.");
    }
  }
  for (const [path, source] of files) {
    if (path !== root) text.set(path, source);
  }
  for (const [path, source] of journal) {
    if (canRetain(bundle, project, path)) text.set(path, source);
  }
  const settings = {...bundle.settings};
  if (project.searchRoots && settings.searchRoots === undefined) settings.searchRoots = project.searchRoots;
  if (mode !== sourcePassMode(settings)) {
    delete settings.bibtex;
    delete settings.rerun;
    if (mode === "single") delete settings.maxPasses;
    if (mode === "auto") settings.rerun = true;
    if (mode === "bibtex") settings.bibtex = true;
  }
  return {
    ...settings,
    format: bundle.format,
    path: root,
    source: files.get(root),
    files: Object.fromEntries(text),
    binaryFiles: {...bundle.binaryFiles, ...Object.fromEntries(figures)},
  };
}

function fitsSourceJob(bundle, project, files) {
  const figures = project.figures ?? new Map();
  if (bundle.resourceCount + project.files.size + figures.size - 1 + files.size > maxResources) return false;
  let bytes = bundle.jobBytes;
  for (const data of figures.values()) bytes += data.byteLength;
  for (const text of [...project.files.values(), ...files.values()]) {
    if (text.length > MAX_SOURCE_BYTES - bytes) return false;
    bytes += new Blob([text]).size;
    if (bytes > MAX_SOURCE_BYTES) return false;
  }
  return true;
}

export function nextSourceJournal(bundle, project, previous, generatedFiles = [], bbl) {
  const files = new Map(Array.from(previous).filter(([path]) => canRetain(bundle, project, path)));
  let changed = false;
  for (const {path, text} of bbl ? [...generatedFiles, bbl] : generatedFiles) {
    if (!canRetain(bundle, project, path)) continue;
    if (files.get(path) !== text) changed = true;
    files.set(path, text);
  }
  if (changed && !fitsSourceJob(bundle, project, files)) {
    return {files: previous, changed: false, limited: true};
  }
  return {files, changed, limited: false};
}
