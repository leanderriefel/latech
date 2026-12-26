import {MAX_PROJECT_BYTES, workbench} from "../engine/source-request.js";
import {browserStore} from "./project.js";

const manifestName = "latech-source.json";

async function readManifest(file) {
  if (file.size > MAX_PROJECT_BYTES) throw new Error(manifestName + " exceeds 1 MiB.");
  let value;
  try {
    const decoder = new TextDecoder("utf-8", {fatal: true});
    value = JSON.parse(decoder.decode(await file.arrayBuffer()));
  } catch {
    throw new Error(manifestName + " must be valid UTF-8 JSON.");
  }
  return value;
}

export async function readSourceBundle(selected, folder, makeFormat) {
  const paths = workbench("bundlePaths", {
    paths:Array.from(selected, file => folder ? file.webkitRelativePath.split("/").slice(1).join("/") : file.name),
  });
  return parseBundle(new Map(paths.map((path, i) => [path, selected[i]])), makeFormat);
}

// Keep file handles and bytes local. The Blood plan names each read and
// chooses which inputs survive initialization and go into IndexedDB.
function reader(files) {
  const loaded = new Map();
  function bytes(path) {
    const file = files.get(path);
    if (!loaded.has(file)) {
      loaded.set(file, file.arrayBuffer().then(buffer => new Uint8Array(buffer)));
    }
    return loaded.get(file);
  }
  async function contents(entries) {
    return Object.fromEntries(await Promise.all(Object.entries(entries).map(async ([name, path]) => [name, await bytes(path)])));
  }
  async function read(plan) {
    const [files, binaryFiles] = await Promise.all([contents(plan.files), contents(plan.binaryFiles)]);
    return {files, binaryFiles};
  }
  return {bytes, read};
}

async function parseBundle(files, makeFormat, saved) {
  const manifestFile = files.get(manifestName);
  if (!manifestFile) throw new Error("Choose a bundle containing " + manifestName + " at its root.");
  const sizes = Object.fromEntries([...files].map(([path, file]) => [path, file.size]));
  const plan = workbench("assemble", {manifest:await readManifest(manifestFile), sizes, saved});
  const {initialization, formatPath:path, resourceCount, settings} = plan;
  const inputs = new Map(plan.inputs.map(name => [name, files.get(name)]));
  let captured;
  if (initialization) {
    const dependencies = reader(files);
    const [source, resources] = await Promise.all([dependencies.bytes(initialization.source), dependencies.read(plan.capture)]);
    captured = await makeFormat({...initialization, source, ...resources});
    inputs.set(manifestName, new Blob([plan.replacement], {type:"application/json"}));
    inputs.set(path, new Blob([captured.bytes]));
  }
  const file = inputs.get(path);
  const {name, jobBytes, byteLength, asBlob} = plan.summary ?? workbench("bundle", {...plan.pending, size:file.size});
  const {bytes, read} = reader(inputs);
  const [data, contents] = await Promise.all([asBlob ? undefined : captured?.bytes ?? bytes(path), read(plan)]);
  return {
    name, resourceCount, byteLength, jobBytes, inputs,
    format:data ? {path, bytes:data} : {path, file},
    ...contents,
    managedOutputs:new Set(settings.managedOutputs),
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
  if (!(inputs instanceof Map)) throw new Error("Invalid saved bundle.");
  workbench("bundlePaths", {paths:[...inputs.keys()], saved:true});
  for (const blob of inputs.values()) {
    if (!(blob instanceof Blob)) throw new Error("Invalid saved bundle file.");
  }
  return parseBundle(inputs, undefined, {name:key[1], byteLength:key[2]});
}

function paths(bundle, project) {
  return {
    project: [...project.files.keys(), ...(project.figures?.keys() ?? [])],
    resources: [...Object.keys(bundle.files), ...Object.keys(bundle.binaryFiles), bundle.format.path],
    managed: [...bundle.managedOutputs],
  };
}

export function sourcePassMode(settings) {
  return workbench("mode", {settings});
}

export function sourceJob(bundle, project, journal = new Map(), mode) {
  const {root, files, figures = new Map()} = project;
  const {settings, keep, files:auxiliary} = workbench("sourceJob", {
    root, files:[...files.keys()],
    ...paths(bundle, project), settings:bundle.settings, mode, searchRoots:project.searchRoots,
    missing:Boolean(project.missingFigures),
  });
  const text = new Map(Object.entries(bundle.files));
  for (const path of auxiliary) text.set(path, files.get(path));
  for (const path of keep) if (journal.has(path)) text.set(path, journal.get(path));
  return {
    ...settings,
    format:bundle.format,
    path:root,
    source:files.get(root),
    files:Object.fromEntries(text),
    binaryFiles:{...bundle.binaryFiles, ...Object.fromEntries(figures)},
  };
}

export function nextSourceJournal(bundle, project, previous, generatedFiles = [], bbl) {
  const figures = project.figures ?? new Map();
  const sizes = [
    ...Array.from(figures.values(), data => data.byteLength),
    ...Array.from(project.files.values(), text => new Blob([text]).size),
  ];
  const generated = (bbl ? [...generatedFiles, bbl] : generatedFiles).map(({path,text}) => ({path,text}));
  const result = workbench("journal", {
    ...paths(bundle, project), previous:Object.fromEntries(previous), generated, sizes,
    bytes:bundle.jobBytes, count:bundle.resourceCount,
  });
  return {...result, files:result.limited ? previous : new Map(Object.entries(result.files))};
}
