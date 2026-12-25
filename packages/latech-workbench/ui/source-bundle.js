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
  return workbench("manifest", {manifest:value});
}

export async function readSourceBundle(selected, folder, makeFormat) {
  const paths = workbench("bundlePaths", {
    paths:Array.from(selected, file => folder ? file.webkitRelativePath.split("/").slice(1).join("/") : file.name),
  });
  return parseBundle(new Map(paths.map((path, i) => [path, selected[i]])), makeFormat);
}

function resources(manifest, files, capturing = false) {
  const sizes = Object.fromEntries([...files].map(([path, file]) => [path, file.size]));
  const plan = workbench("resources", {manifest, sizes, capturing});
  const entries = group => Object.entries(group).map(([name, path]) => [name, files.get(path), path]);
  const text = entries(plan.files);
  const binary = entries(plan.binaryFiles);
  const all = [...text, ...binary];
  const inputs = new Map(all.map(([, file, path]) => [path, file]));
  const {resourceBytes, settings} = plan;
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
  return {resourceCount:all.length, inputs, resourceBytes, read, bytes, settings};
}

async function buildFormat(init, files, makeFormat) {
  if (!makeFormat) throw new Error("A saved bundle must contain a captured .ltf file.");
  const dependencies = resources(init, files);
  const [buffer, inputs] = await Promise.all([files.get(init.source).arrayBuffer(), dependencies.read()]);
  return makeFormat({...init, source:new Uint8Array(buffer), ...inputs});
}

async function parseBundle(files, makeFormat) {
  let manifestFile = files.get(manifestName);
  if (!manifestFile) throw new Error("Choose a bundle containing " + manifestName + " at its root.");
  const {initialization, ...manifest} = await readManifest(manifestFile);
  const formatPath = manifest.format;
  const {resourceCount, inputs, resourceBytes, read, bytes, settings} = resources(manifest, files, !!initialization);
  const managedOutputs = new Set(settings.managedOutputs);

  let formatFile = files.get(formatPath);
  let captured;
  if (initialization) {
    manifestFile = new Blob([JSON.stringify(manifest)], {type: "application/json"});
    if (manifestFile.size > MAX_PROJECT_BYTES) throw new Error(manifestName + " exceeds 1 MiB.");
    captured = await buildFormat(initialization, files, makeFormat);
    formatFile = new Blob([captured.bytes]);
  }
  const {name, jobBytes, byteLength, asBlob} = workbench("bundle", {
    path:formatPath, name:manifest.name, size:formatFile?.size, resourceBytes,
  });
  inputs.set(manifestName, manifestFile);
  inputs.set(formatPath, formatFile);
  const formatInput = asBlob ? undefined : captured?.bytes ?? bytes(formatFile);
  const [data, contents] = await Promise.all([formatInput, read()]);
  const format = data ? {path: formatPath, bytes: data} : {path: formatPath, file: formatFile};
  return {
    name, resourceCount, byteLength, jobBytes,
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
  if (!(inputs instanceof Map)) throw new Error("Invalid saved bundle.");
  workbench("bundlePaths", {paths:[...inputs.keys()], saved:true});
  for (const blob of inputs.values()) {
    if (!(blob instanceof Blob)) throw new Error("Invalid saved bundle file.");
  }
  const bundle = await parseBundle(inputs);
  if (bundle.name !== key[1] || bundle.byteLength !== key[2] || bundle.inputs.size !== inputs.size) {
    throw new Error("The saved bundle is incomplete or damaged. Choose the original files again.");
  }
  return bundle;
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
  const {settings, keep} = workbench("sourceJob", {
    ...paths(bundle, project), settings:bundle.settings, mode, searchRoots:project.searchRoots,
    missing:Boolean(project.missingFigures),
  });
  const text = new Map(Object.entries(bundle.files));
  for (const [path, source] of files) if (path !== root) text.set(path, source);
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
  let bytes = bundle.jobBytes;
  for (const data of figures.values()) bytes += data.byteLength;
  for (const text of project.files.values()) bytes += new Blob([text]).size;
  const generated = (bbl ? [...generatedFiles, bbl] : generatedFiles).map(({path,text}) => ({path,text}));
  const result = workbench("journal", {
    ...paths(bundle, project), previous:Object.fromEntries(previous), generated, bytes,
    count:bundle.resourceCount + project.files.size + figures.size - 1,
  });
  return {...result, files:result.limited ? previous : new Map(Object.entries(result.files))};
}
