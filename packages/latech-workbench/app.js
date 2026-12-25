import {MAX_PROJECT_BYTES, REFERENCE_BATCH} from "./engine/source-request.js";
import {attachEditor} from "./ui/editor.js";
import {icon, installIcons} from "./ui/icons.js";
import {updateBuild, updatePreview, updateProblems} from "./ui/panels.js";
import {
  canonicalPath, examples, fileName, fileTree, forgetFolder, includedPath, openProject,
  projectPaths, readProjectFolder, savedFolders, saveProject, sourceExtensions,
} from "./ui/project.js";
import {
  forgetBundle, nextSourceJournal, readSourceBundle, reopenBundle, saveBundle, savedBundles, sourceJob, sourcePassMode,
} from "./ui/source-bundle.js";

const byId = id => document.getElementById(id);
const rootSelect = byId("root-file");
const profileSelect = byId("build-profile");
const passSelect = byId("source-passes");
const compileButton = byId("compile");
const fileMenu = byId("file-menu");
const projectsDialog = byId("projects-dialog");
const projectFeedback = byId("project-feedback");
const fileDialog = byId("file-dialog");
const deleteDialog = byId("delete-dialog");
const bundleDialog = byId("bundle-dialog");
const savedSelect = byId("saved-bundles");
const filePath = byId("file-path");
const profileNames = {article: "Browser article", "source-format": "Source format"};

let project;
let restoreError;
try {
  project = await openProject();
} catch (error) {
  restoreError = error;
  project = await openProject(examples[0].id);
}
const collapsedFolders = new Set();
const treeButtons = new Map();
const referenceSummaries = new Map();
const workerModule = import("./engine/client.js");
let engine;
let analyzer;
let backend;
let sourceCapability = "checking";
let sourceBundle;
let sourceJournal = new Map();
let supportsSourceFormatHandles = false;
let supportsSourceFormatCapture = false;
let formatBuilder;
let preparedSourceFormat;
let releasingSourceFormat;
let probePending = false;
let bundleLoadRequest = 0;
let build = null;
let renderedBuild;
let pdf = null;
let revision = 0;
let buildRequest = 0;
let analysisRequest = 0;
let analysisTimer;
let storageTimer;
let unsaved = false;
let analysis = {diagnostics: [], pending: false, error: false};
let compilerDiagnostics = [];
let renamingPath = null;
let deletingPath = null;

const editor = attachEditor(source => {
  project.files.set(project.active, source);
  sourceChanged(260);
});

function status(message, error = false) {
  const element = byId("status-message");
  if (element.textContent !== message) element.textContent = message;
  element.dataset.tone = error ? "error" : "neutral";
}

function setEngineState(value) {
  if (value) backend = value;
  const name = byId("engine-status");
  if (backend?.state === "ready") {
    name.textContent = profileNames[project.profile] + " · WebAssembly";
  } else {
    name.textContent = backend?.state === "unavailable" ? "Engine unavailable" : "Starting WebAssembly…";
  }
}

async function getEngine() {
  const {createEngineClient} = await workerModule;
  return engine ??= createEngineClient();
}

async function request(type, payload) {
  return (await getEngine()).request(type, payload);
}

async function compileSourceBundle(input, id) {
  if (!supportsSourceFormatHandles) {
    if (Object.hasOwn(input.format, "file")) throw new Error("Large bundles require retained source-format support.");
    return request("compile-source", input);
  }
  const {format, ...job} = input;
  const preparing = preparedSourceFormat ??= (async () => {
    await releasingSourceFormat;
    return (await getEngine()).loadSourceFormat(format);
  })();
  let attached;
  try {
    attached = await preparing;
    if (id !== buildRequest) return;
    return await attached.compileSourcePdf(job);
  } catch (error) {
    if (preparedSourceFormat === preparing &&
        (!attached || attached.disposed || error.code === "formatHandle" || error.code === "wasmExecution")) {
      preparedSourceFormat = undefined;
    }
    throw error;
  }
}

function replaceSourceBundle(bundle) {
  const previous = preparedSourceFormat;
  preparedSourceFormat = undefined;
  if (previous) {
    releasingSourceFormat = previous.then(format => format.dispose(), () => {}).catch(() => {
      engine?.dispose();
      engine = undefined;
    });
  }
  sourceBundle = bundle;
  passSelect.value = sourcePassMode(bundle.settings);
  byId("source-passes-picker").hidden = false;
}

function sourceProfileIssue() {
  if (project.profile !== "source-format") return null;
  if (sourceCapability === "checking") {
    return {heading: "Checking engine support", text: "WebAssembly is loading in this browser."};
  }
  if (sourceCapability === "unsupported") {
    return {heading: "Source format unavailable", text: "This WebAssembly build does not provide source-format compilation."};
  }
  if (sourceCapability === "unavailable") {
    return {heading: "Engine could not start", text: "Retry the engine to check source-format support."};
  }
  if (!sourceBundle) {
    return {heading: "Bundle required", text: "Load a local source-format bundle to compile this project."};
  }
  return null;
}

function renderSourceProfile() {
  const active = project.profile === "source-format";
  byId("source-profile").hidden = !active;
  setEngineState();
  if (!active) return;
  const issue = sourceProfileIssue();
  byId("source-profile-name").textContent = sourceBundle?.name ?? "Source-format bundle";
  byId("source-profile-status").textContent = issue?.text ??
    sourceBundle.format.path + " · " + (sourceBundle.settings.backend ?? "native") +
    " · " + sourceBundle.resourceCount + (sourceBundle.resourceCount === 1 ? " resource" : " resources");
  byId("manage-source-bundle").disabled = sourceCapability === "checking" || sourceCapability === "unsupported";
  byId("manage-bundle-label").textContent = sourceCapability === "unavailable" ? "Retry engine" :
    sourceBundle ? "Change bundle" : "Load bundle";
}

async function probeEngine() {
  if (probePending) return;
  probePending = true;
  sourceCapability = "checking";
  renderBuild();
  try {
    const result = await request("probe");
    setEngineState(result.backend);
    sourceCapability = result.supportsSourcePdf ? "ready" : "unsupported";
    supportsSourceFormatHandles = result.supportsSourceFormatHandles === true;
    supportsSourceFormatCapture = result.supportsSourceFormatCapture === true;
  } catch (error) {
    setEngineState(error.backend);
    sourceCapability = error.code === "request" ? "unsupported" : "unavailable";
  } finally {
    probePending = false;
    renderBuild();
    const issue = sourceProfileIssue();
    if (issue) status(issue.text);
  }
}

function storageStatus(saved) {
  byId("storage-status").textContent = !saved ? "Browser storage unavailable" :
    project.missingFigures ? "Sources saved · Figures unavailable" : "Saved in this browser";
}

function storeProject() {
  clearTimeout(storageTimer);
  storageTimer = undefined;
  const saved = saveProject(project);
  if (saved) {
    unsaved = false;
    window.removeEventListener("beforeunload", protectEdits);
  }
  storageStatus(saved);
  return saved;
}

function protectEdits(event) {
  if (storeProject()) return;
  event.preventDefault();
  event.returnValue = true;
}

function saveSoon() {
  clearTimeout(storageTimer);
  byId("storage-status").textContent = "Saving…";
  storageTimer = setTimeout(storeProject, 240);
}

function setPane(pane) {
  byId("workspace").dataset.pane = pane;
  for (const button of document.querySelectorAll("[data-pane][aria-pressed]")) {
    button.setAttribute("aria-pressed", button.dataset.pane === pane);
  }
  editor.sync();
}

function setOutput(name) {
  byId("problems").hidden = name !== "problems";
  byId("build-details").hidden = name !== "build";
  for (const button of document.querySelectorAll("button[data-output]")) {
    button.setAttribute("aria-pressed", button.dataset.output === name);
  }
}

function textNode(tag, text, className) {
  const element = document.createElement(tag);
  element.textContent = text;
  if (className) element.className = className;
  return element;
}

function fileIcon(path) {
  const style = /\.(?:sty|cls)$/i.test(path);
  const graphic = icon(style ? "macro" : "code");
  if (style) graphic.classList.add("style-icon");
  return graphic;
}

function openFile(path, focus) {
  if (!project.files.has(path)) return;
  setPane("source");
  if (project.active !== path) {
    treeButtons.get(project.active)?.removeAttribute("aria-current");
    project.active = path;
    treeButtons.get(path)?.setAttribute("aria-current", "true");
    if (!project.tabs.includes(path)) project.tabs.push(path);
    renderActiveFile();
    scheduleAnalysis();
    saveSoon();
  }
  if (focus) editor.focus();
}

function closeTab(path) {
  if (project.tabs.length === 1) return;
  const index = project.tabs.indexOf(path);
  project.tabs.splice(index, 1);
  if (path === project.active) {
    openFile(project.tabs[Math.max(0, index - 1)], true);
  } else {
    renderTabs();
    editor.focus();
    saveSoon();
  }
}

function renderTabs() {
  const tabs = byId("file-tabs");
  const elements = project.tabs.map(path => {
    const active = path === project.active;
    const tab = document.createElement("div");
    tab.className = "file-tab";
    tab.dataset.active = active;
    const select = document.createElement("button");
    select.type = "button";
    select.className = "file-tab-select";
    select.title = path;
    select.setAttribute("aria-label", "Edit " + path);
    if (active) select.setAttribute("aria-current", "true");
    select.append(fileIcon(path), textNode("span", fileName(path), "tree-name"));
    select.addEventListener("click", () => openFile(path, true));
    tab.append(select);
    if (project.tabs.length > 1) {
      const close = document.createElement("button");
      close.type = "button";
      close.className = "file-tab-close";
      close.title = "Close " + path;
      close.setAttribute("aria-label", close.title);
      close.append(icon("close"));
      close.addEventListener("click", () => closeTab(path));
      tab.append(close);
    }
    return tab;
  });
  tabs.replaceChildren(...elements);
  const active = tabs.querySelector('[data-active="true"]');
  if (active) {
    if (active.offsetLeft < tabs.scrollLeft) tabs.scrollLeft = active.offsetLeft;
    if (active.offsetLeft + active.offsetWidth > tabs.scrollLeft + tabs.clientWidth) {
      tabs.scrollLeft = active.offsetLeft + active.offsetWidth - tabs.clientWidth;
    }
  }
}

function treeFile({path, name}) {
  const item = document.createElement("li");
  const select = document.createElement("button");
  select.type = "button";
  select.className = "tree-file";
  const figure = project.figures.get(path);
  select.title = path;
  if (figure === null) {
    select.disabled = true;
    select.title = "Figure unavailable. Choose the original folder again to recover " + path + ".";
    select.append(icon("warning"));
  } else if (figure) {
    select.title = "Download " + path;
    select.append(icon("download"));
    select.setAttribute("aria-label", select.title);
    select.addEventListener("click", () => download(path, new Blob([figure])));
  } else {
    select.append(fileIcon(path));
    treeButtons.set(path, select);
    select.addEventListener("click", () => openFile(path, true));
  }
  select.append(textNode("span", name, "tree-name"));
  if (path === project.root) select.append(textNode("span", "Root", "root-marker"));
  item.append(select);
  return item;
}

function treeList(tree, parent = "") {
  const list = document.createElement("ul");
  list.className = "tree-list";
  const root = tree.files.find(entry => entry.path === project.root);
  if (root) list.append(treeFile(root));
  const folders = Array.from(tree.folders).sort(([first], [second]) => first.localeCompare(second));
  for (const [name, folder] of folders) {
    const path = parent + name + "/";
    const nested = treeList(folder, path);
    const item = document.createElement("li");
    const toggle = document.createElement("button");
    toggle.type = "button";
    toggle.className = "tree-folder";
    nested.hidden = collapsedFolders.has(path);
    toggle.setAttribute("aria-expanded", !nested.hidden);
    const chevron = icon("chevron");
    chevron.classList.add("tree-chevron");
    toggle.append(chevron, icon("folder"), textNode("span", name, "tree-name"));
    toggle.addEventListener("click", () => {
      nested.hidden = !nested.hidden;
      if (nested.hidden) collapsedFolders.add(path);
      else collapsedFolders.delete(path);
      toggle.setAttribute("aria-expanded", !nested.hidden);
    });
    item.append(toggle, nested);
    list.append(item);
  }
  const files = tree.files.filter(entry => entry !== root).sort((first, second) => first.name.localeCompare(second.name));
  for (const file of files) list.append(treeFile(file));
  return list;
}

function renderTree() {
  const entries = new Map([...project.files, ...project.figures]);
  byId("file-count").textContent = entries.size + (entries.size === 1 ? " file" : " files");
  treeButtons.clear();
  byId("file-tree").replaceChildren(treeList(fileTree(entries)));
  treeButtons.get(project.active)?.setAttribute("aria-current", "true");
}

function renderProject() {
  byId("project-name").textContent = project.name;
  renderTree();
  byId("delete-file").disabled = project.files.size < 2;
  const options = Array.from(project.files.keys()).sort().map(path => new Option(path, path));
  rootSelect.replaceChildren(...options);
  rootSelect.value = project.root;
  profileSelect.value = project.profile;
  renderActiveFile();
}

function renderActiveFile() {
  byId("active-path").textContent = project.active;
  byId("active-path").title = project.active;
  editor.open(project.active, project.files.get(project.active));
  renderTabs();
}

function jumpTo(location) {
  openFile(location.path, false);
  editor.select(location, project.files.get(location.path));
}

function showProblems() {
  setPane("source");
  setOutput("problems");
  document.querySelector('[data-output="problems"]').focus();
}

function renderProblems() {
  const keys = new Set(compilerDiagnostics.map(item => item.path + "\n" + item.message));
  const diagnostics = [...compilerDiagnostics, ...analysis.diagnostics.filter(item => !keys.has(item.path + "\n" + item.message))];
  updateProblems(diagnostics, project, jumpTo, analysis.pending, analysis.error);
}

async function editorDiagnostics({path: active, diagnostics, references, summary}, id) {
  if (!references) return diagnostics;
  const {files, root} = project;
  referenceSummaries.set(active, {...summary, source: files.get(active)});
  const paths = new Set([root]);
  const labels = new Set();
  const queue = [root];
  for (let start = 0; start < queue.length;) {
    // Limit both the number of small files and the size of the strings cloned
    // in one message. The worker applies the exact UTF-8 limit per file.
    const pending = new Map();
    let remaining = MAX_PROJECT_BYTES;
    let end = start;
    while (end < queue.length && pending.size < REFERENCE_BATCH) {
      const path = queue[end];
      const source = files.get(path);
      const size = path.length + source.length;
      if (size <= MAX_PROJECT_BYTES && referenceSummaries.get(path)?.source !== source) {
        if (size > remaining) break;
        remaining -= size;
        pending.set(path, source);
      }
      end++;
    }
    if (pending.size) {
      const {summaries} = await analyzer.request("references", {files: Object.fromEntries(pending)});
      if (id !== analysisRequest) return diagnostics;
      for (const [path, value] of Object.entries(summaries)) {
        referenceSummaries.set(path, {...value, source: pending.get(path)});
      }
    }
    while (start < end) {
      const path = queue[start++];
      const file = referenceSummaries.get(path);
      if (!file || file.source !== files.get(path)) continue;
      for (const name of file.labels) labels.add(name);
      for (const input of file.inputs) {
        const child = includedPath(files, path, input);
        if (child && !paths.has(child)) {
          paths.add(child);
          queue.push(child);
        }
      }
    }
  }
  if (!paths.has(active)) return diagnostics;
  const resolved = new Set(references.filter(item => labels.has(item.name)).map(item => item.start));
  return diagnostics.filter(item => item.code !== "L0011" || !resolved.has(item.span.start));
}

function scheduleAnalysis(delay = 0) {
  const id = ++analysisRequest;
  const current = project;
  const path = project.active;
  const source = project.files.get(path);
  analysis = {diagnostics: [], pending: true, error: false};
  renderProblems();
  clearTimeout(analysisTimer);
  async function check() {
    try {
      const {createEngineClient} = await workerModule;
      analyzer ??= createEngineClient();
      const result = await analyzer.request("diagnose", {source, path});
      if (analysisRequest !== id || project !== current) return;
      const diagnostics = await editorDiagnostics(result, id);
      if (analysisRequest !== id || project !== current) return;
      analysis = {
        diagnostics: diagnostics.map(item => ({...item, path: item.path ?? path, kind: "Editor"})),
        pending: false,
        error: false,
      };
    } catch {
      if (analysisRequest !== id || project !== current) return;
      analysis = {diagnostics: [], pending: false, error: true};
    }
    renderProblems();
  }
  if (delay) analysisTimer = setTimeout(check, delay);
  else void check();
}

function renderBuild() {
  const waiting = build?.status === "working";
  const blocked = sourceProfileIssue();
  compileButton.disabled = waiting || Boolean(blocked);
  compileButton.setAttribute("aria-busy", waiting);
  byId("compile-label").textContent = waiting ? "Compiling…" : "Compile PDF";
  let state = "idle";
  if (blocked) state = "blocked";
  else if (waiting) state = "working";
  else if (build?.status === "failed" && build.revision === revision) state = "failed";
  else if (pdf?.revision === revision) state = build?.needsRerun ? "rerun" : "ready";
  else if (pdf || build?.status === "obsolete") state = "stale";
  updatePreview(pdf, state, blocked);
  if (build !== renderedBuild) {
    updateBuild(build, project, openFile);
    renderedBuild = build;
  }
  renderSourceProfile();
}

function sourceChanged(delay = 0) {
  revision++;
  compilerDiagnostics = [];
  unsaved = true;
  window.addEventListener("beforeunload", protectEdits);
  saveSoon();
  scheduleAnalysis(delay);
  renderBuild();
  if (build?.status !== "working") status(sourceProfileIssue()?.text ?? "Source changed. Compile to update the PDF.");
}

function clearBuild() {
  ++buildRequest;
  build = null;
  sourceJournal.clear();
  compilerDiagnostics = [];
  if (pdf) URL.revokeObjectURL(pdf.url);
  pdf = null;
}

function setRoot(path) {
  if (path === project.root) return;
  project.root = path;
  sourceJournal.clear();
}

function replacePdf(output, path) {
  if (!(output.pdf instanceof Uint8Array) || output.pdf.length === 0) throw new Error("The compiler did not return a PDF.");
  const previous = pdf;
  const url = URL.createObjectURL(new Blob([output.pdf], {type: "application/pdf"}));
  pdf = {url, revision, path, bytes: output.pdf.length, pageCount: output.pageCount};
  if (previous) URL.revokeObjectURL(previous.url);
}

function reportCompilation(diagnostics) {
  const texOutput = [];
  compilerDiagnostics = [];
  for (const diagnostic of diagnostics) {
    const message = diagnostic.message;
    const write = /^TeX write(?: \(log\))?: /.exec(message);
    if (diagnostic.severity === "warning" && write && !/\bwarning\b/i.test(message)) {
      texOutput.push(message.slice(write[0].length));
    } else {
      compilerDiagnostics.push({...diagnostic, kind: "Compiler"});
    }
  }
  return texOutput;
}

async function compile() {
  if (build?.status === "working") return;
  const issue = sourceProfileIssue();
  if (issue) {
    status(issue.text);
    return;
  }
  const id = ++buildRequest;
  const path = project.root;
  const profile = project.profile;
  const sourceFormat = profile === "source-format";
  const submitted = revision;
  const start = performance.now();
  build = {status: "working", path, revision: submitted, profile: profileNames[profile], backend};
  if (sourceFormat) {
    build.format = sourceBundle.format.path;
    build.driver = sourceBundle.settings.backend ?? "native";
  }
  compilerDiagnostics = [];
  renderBuild();
  renderProblems();
  status("Compiling " + path + "…");
  try {
    const result = sourceFormat ? await compileSourceBundle(sourceJob(sourceBundle, project, sourceJournal, passSelect.value), id) :
      await request("compile", {
        source: project.files.get(path), path,
        files: Object.fromEntries(Array.from(project.files).filter(([filename]) => filename !== path)),
      });
    if (id !== buildRequest) return;
    setEngineState(result.backend);
    if (submitted === revision) {
      const journal = sourceFormat ?
        nextSourceJournal(sourceBundle, project, sourceJournal, result.sourceMap?.generatedFiles, result.bibliography?.bbl) : null;
      const texOutput = reportCompilation(result.diagnostics ?? []);
      replacePdf(result, path);
      if (journal) sourceJournal = journal.files;
      build = {
        ...build, status: "compiled", elapsed: performance.now() - start, backend,
        sourceMap: result.sourceMap, inputMode: result.inputMode, texOutput,
        passCount: result.passCount,
        bibliography: result.bibliography,
        needsRerun: journal?.changed && result.passCount === undefined,
        journalLimited: journal?.limited,
        retainedCount: journal?.files.size,
      };
      const followUp = journal?.limited ? " Managed output exceeds the job limit. Reduce the inputs to retain it." :
        build.needsRerun ? " Managed files changed. Compile PDF again to use them." : "";
      const passes = result.passCount ? " in " + result.passCount + (result.passCount === 1 ? " pass" : " passes") : "";
      status("Compiled " + path + passes + "." + followUp);
    } else {
      build = {...build, status: "obsolete", elapsed: performance.now() - start, backend};
      status("Source changed during compilation. Compile again to update the PDF.");
    }
  } catch (error) {
    if (id !== buildRequest) return;
    setEngineState(error.backend ?? {label: "Latech WASM", state: backend?.state ?? "unavailable"});
    if (submitted === revision) {
      const diagnostics = error.diagnostics?.length ? error.diagnostics : [{message: error.message, code: error.code, severity: "error"}];
      const texOutput = reportCompilation(diagnostics);
      build = {...build, status: "failed", elapsed: performance.now() - start, backend, sourceMap: error.sourceMap, texOutput};
      setOutput("problems");
      status(sourceFormat && sourceJournal.size && error.code === "inputLimit" ?
        "Build exceeded the job limit. Reduce the inputs or reload the bundle to clear retained files." :
        "Build failed. See Problems for details.", true);
    } else {
      build = {...build, status: "obsolete", elapsed: performance.now() - start, backend};
      status("Source changed during compilation. Compile again to update the PDF.");
    }
  }
  renderProblems();
  renderBuild();
}

function changeProfile() {
  project.profile = profileSelect.value;
  clearBuild();
  sourceChanged();
  if (!sourceProfileIssue()) status(profileNames[project.profile] + " profile selected. Compile to preview.");
}

function bundleFeedback(text, error = false) {
  const feedback = byId("bundle-feedback");
  feedback.textContent = text;
  feedback.dataset.tone = error ? "error" : "neutral";
}

async function showSavedBundles(id, reportUnavailable = false) {
  const choices = byId("saved-choices");
  choices.hidden = true;
  const save = byId("save-bundle");
  save.disabled = true;
  try {
    const copies = await savedBundles();
    if (id !== bundleLoadRequest) return;
    savedSelect.replaceChildren(...copies.map(({label}, index) => new Option(label, index)));
    choices.disabled = false;
    choices.hidden = !copies.length;
    save.disabled = !sourceBundle;
    byId("reopen-bundle").onclick = () => {
      const {key} = copies[savedSelect.selectedIndex];
      loadBundle(() => reopenBundle(key));
    };
    byId("forget-bundle").onclick = () => {
      const {key, label} = copies[savedSelect.selectedIndex];
      if (confirm("Forget the saved copy of " + label + "? This leaves the original files unchanged.")) {
        updateSavedBundles(() => forgetBundle(key), "Saved copy removed.");
      }
    };
  } catch {
    if (reportUnavailable && id === bundleLoadRequest) {
      bundleFeedback("Browser storage unavailable. You can still load local files.", true);
    }
  }
}

function stopFormatBuild() {
  formatBuilder?.dispose();
  formatBuilder = undefined;
  byId("cancel-format").hidden = true;
  byId("download-format").disabled = false;
}

function beginBundleAction(message) {
  stopFormatBuild();
  byId("saved-choices").disabled = true;
  byId("save-bundle").disabled = true;
  bundleFeedback(message);
  return ++bundleLoadRequest;
}

async function updateSavedBundles(action, message) {
  const id = beginBundleAction("Updating browser storage…");
  try {
    await action();
    if (id === bundleLoadRequest) bundleFeedback(message);
  } catch (error) {
    if (id === bundleLoadRequest) bundleFeedback("Could not update browser storage. " + error.message, true);
  } finally {
    if (id === bundleLoadRequest) void showSavedBundles(id);
  }
}

function manageBundle() {
  if (sourceCapability === "unavailable") {
    void probeEngine();
    return;
  }
  byId("save-bundle").hidden = !sourceBundle;
  byId("download-format").hidden = !sourceBundle;
  bundleFeedback(sourceBundle ? "Current bundle " + sourceBundle.name + "." :
    "To save a local bundle after loading it, choose Change bundle.");
  bundleDialog.showModal();
  void showSavedBundles(++bundleLoadRequest, true);
}

async function loadBundle(read) {
  const id = beginBundleAction("Reading local bundle…");
  let built;
  async function makeFormat(input) {
    if (!supportsSourceFormatCapture) throw new Error("This WebAssembly build cannot create formats. Choose a saved .ltf bundle.");
    const {createEngineClient} = await workerModule;
    if (id !== bundleLoadRequest || !bundleDialog.open) throw new Error("Format build canceled.");
    bundleFeedback("Building " + input.outputPath + " from " + input.path + " in this browser…");
    byId("cancel-format").hidden = false;
    byId("download-format").disabled = true;
    formatBuilder = createEngineClient();
    try {
      const snapshot = await formatBuilder.request("make-source-format", input);
      built = snapshot.path;
      return snapshot;
    } finally {
      if (id === bundleLoadRequest) stopFormatBuild();
    }
  }
  try {
    const bundle = await read(makeFormat);
    if (id !== bundleLoadRequest || !bundleDialog.open) return;
    replaceSourceBundle(bundle);
    bundleDialog.close();
    clearBuild();
    sourceChanged();
    status(built ? "Built " + built + ". Compile to preview or choose Change bundle to download it." :
      "Loaded " + bundle.name + ". Compile to preview.");
  } catch (error) {
    if (id === bundleLoadRequest && bundleDialog.open) {
      const path = error.diagnostics?.[0]?.path;
      bundleFeedback(path ? path + ": " + error.message : error.message, true);
      void showSavedBundles(id);
    }
  }
}

function selectProject(next) {
  projectsDialog.close();
  referenceSummaries.clear();
  project = next;
  revision = 0;
  clearBuild();
  collapsedFolders.clear();
  editor.reset();
  setPane("source");
  setOutput("problems");
  renderProject();
  storageStatus(true);
  scheduleAnalysis();
  renderBuild();
  void compile();
}

async function switchProject(id, selected) {
  if (id === project.id) return projectsDialog.close();
  const controller = new AbortController();
  const cancel = () => controller.abort();
  projectsDialog.addEventListener("close", cancel);
  const choices = byId("project-choices");
  choices.inert = true;
  projectFeedback.textContent = "Opening project…";
  try {
    if (unsaved && !storeProject()) throw new Error("Could not save your edits. Free browser storage before switching projects.");
    if (storageTimer) storeProject();
    const next = selected ? await readProjectFolder(selected, project.profile, controller.signal) : await openProject(id);
    if (controller.signal.aborted || !projectsDialog.open || !saveProject(next, Boolean(selected))) {
      if (selected) await forgetFolder(next.id, next.figures.size);
      throw new Error("Could not save this project. Free browser storage or choose a smaller folder.");
    }
    selectProject(next);
  } catch (error) {
    if (!controller.signal.aborted) projectFeedback.textContent = error.message;
  } finally {
    projectsDialog.removeEventListener("close", cancel);
    choices.inert = false;
  }
}

function projectChoice(entry, folder) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "example-choice";
  const current = entry.id === project.id;
  if (current) button.setAttribute("aria-current", "true");
  const description = document.createElement("span");
  description.append(textNode("strong", entry.name), textNode("small", entry.description));
  button.append(icon(folder ? "folder" : "paper"), description, icon(current ? "check" : "next"));
  button.addEventListener("click", () => switchProject(entry.id));
  if (!folder || current) return button;
  const row = document.createElement("div");
  row.className = "saved-project";
  const forget = document.createElement("button");
  forget.type = "button";
  forget.className = "icon-button";
  forget.title = "Forget " + entry.name;
  forget.setAttribute("aria-label", forget.title);
  forget.append(icon("trash"));
  forget.addEventListener("click", async () => {
    if (!confirm("Forget the browser copy of " + entry.name + " and its edits? The original folder stays unchanged.")) return;
    row.inert = true;
    try {
      await forgetFolder(entry.id);
      row.remove();
    } catch (error) {
      row.inert = false;
      projectFeedback.textContent = error.message;
    }
  });
  row.append(button, forget);
  return row;
}

function showProjects() {
  projectFeedback.textContent = "";
  const saved = byId("saved-projects");
  saved.replaceChildren();
  try {
    saved.replaceChildren(...savedFolders().map(entry => projectChoice(entry, true)));
  } catch {
    projectFeedback.textContent = "Browser storage unavailable.";
  }
  byId("examples-list").replaceChildren(...examples.map(example => projectChoice(example, false)));
  projectsDialog.showModal();
}

function beginFileDialog(path) {
  fileMenu.open = false;
  renamingPath = path;
  byId("file-dialog-heading").textContent = path ? "Rename file" : "New file";
  byId("file-dialog-note").textContent = path ? "Update any TeX commands that reference this path after renaming." :
    "Use a slash to place a file in a subfolder.";
  byId("save-file").textContent = path ? "Rename file" : "Create file";
  byId("file-form-error").textContent = "";
  filePath.value = path ?? "";
  fileDialog.showModal();
  filePath.select();
}

function addOrRename(event) {
  event.preventDefault();
  let path;
  try {
    path = canonicalPath(filePath.value);
    const others = Array.from(project.files.keys()).filter(existing => existing !== renamingPath);
    projectPaths(others, project.figures.keys()).add(path);
  } catch (error) {
    byId("file-form-error").textContent = error.message;
    filePath.focus();
    return;
  }
  fileDialog.close();
  if (path === renamingPath) return;
  if (renamingPath) {
    project.files.set(path, project.files.get(renamingPath));
    project.files.delete(renamingPath);
    referenceSummaries.delete(renamingPath);
    if (project.root === renamingPath) setRoot(path);
    project.tabs = project.tabs.map(tab => tab === renamingPath ? path : tab);
  } else {
    project.files.set(path, "");
    project.tabs.push(path);
  }
  project.active = path;
  renderProject();
  sourceChanged();
  setPane("source");
  editor.focus();
}

function confirmDelete() {
  fileMenu.open = false;
  if (project.files.size < 2) return;
  deletingPath = project.active;
  deleteDialog.returnValue = "";
  byId("delete-note").textContent = deletingPath + " will be removed from this project.";
  deleteDialog.showModal();
}

function deleteFile() {
  if (deleteDialog.returnValue !== "delete" || !project.files.has(deletingPath)) return;
  const deletingRoot = project.root === deletingPath;
  project.files.delete(deletingPath);
  referenceSummaries.delete(deletingPath);
  project.tabs = project.tabs.filter(tab => tab !== deletingPath);
  if (deletingRoot) {
    const remaining = Array.from(project.files.keys());
    setRoot(remaining.find(path => /\.(?:tex|ltx)$/i.test(path)) ?? remaining[0]);
  }
  project.active = project.tabs.at(-1) ?? project.root;
  if (!project.tabs.length) project.tabs.push(project.active);
  renderProject();
  sourceChanged();
  if (deletingRoot) status("Root file changed to " + project.root + ".");
  byId("file-menu").querySelector("summary").focus();
}

function download(path, blob) {
  const link = document.createElement("a");
  const url = URL.createObjectURL(blob);
  link.href = url;
  link.download = fileName(path);
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

async function importFiles(input, folder) {
  const incoming = Array.from(input.files);
  input.value = "";
  if (!incoming.length) return;
  const current = project;
  const selected = folder ? incoming.filter(file => sourceExtensions.test(file.name)) : incoming;
  if (!selected.length) {
    status("No TeX source files found in this folder.", true);
    return;
  }
  try {
    const decoder = new TextDecoder("utf-8", {fatal: true});
    const imported = await Promise.all(selected.map(async file => {
      const relative = folder ? file.webkitRelativePath : file.name;
      const path = canonicalPath(relative);
      try {
        return [path, decoder.decode(await file.arrayBuffer())];
      } catch {
        throw new Error(path + " could not be read as UTF-8 text.");
      }
    }));
    if (project !== current) return;
    const files = new Map(project.files);
    const paths = projectPaths(files.keys(), project.figures.keys());
    for (const [path, content] of imported) {
      try {
        paths.add(path);
      } catch (error) {
        throw new Error(path + ". " + error.message);
      }
      files.set(path, content);
    }
    project.files = files;
    const first = imported.find(([path]) => fileName(path).toLowerCase() === "main.tex")?.[0] ?? imported[0][0];
    project.active = first;
    if (!project.tabs.includes(first)) project.tabs.push(first);
    renderProject();
    sourceChanged();
    setPane("source");
    const skipped = incoming.length - selected.length;
    status("Imported " + imported.length + (imported.length === 1 ? " file" : " files") +
      (skipped ? ". Skipped " + skipped + " files outside the TeX source formats." : "."));
  } catch (error) {
    if (project === current) status("Import failed. " + error.message, true);
  }
}

installIcons();
if (/Mac|iPhone|iPad/.test(navigator.platform)) byId("compile-shortcut").textContent = "⌘ ↵";
byId("open-projects").addEventListener("click", showProjects);
byId("open-folder").addEventListener("click", () => byId("project-folder").click());
byId("project-folder").addEventListener("change", ({target}) => {
  const selected = Array.from(target.files);
  target.value = "";
  if (selected.length) void switchProject(null, selected);
});
compileButton.addEventListener("click", compile);
profileSelect.addEventListener("change", changeProfile);
passSelect.addEventListener("change", () => {
  sourceJournal.clear();
  sourceChanged();
  status("Pass settings changed. Compile to update the PDF.");
});
byId("manage-source-bundle").addEventListener("click", manageBundle);
byId("save-bundle").addEventListener("click", () => {
  updateSavedBundles(() => saveBundle(sourceBundle), "Saved a copy of " + sourceBundle.name + " in this browser.");
});
byId("download-format").addEventListener("click", () => {
  const path = sourceBundle.format.path;
  download(path, sourceBundle.inputs.get(path));
});
byId("cancel-format").addEventListener("click", () => {
  const id = beginBundleAction("Format build canceled.");
  void showSavedBundles(id);
});
bundleDialog.addEventListener("close", () => {
  ++bundleLoadRequest;
  stopFormatBuild();
});
for (const [action, picker, folder] of [["choose-bundle-folder", "bundle-folder-input", true], ["choose-bundle-files", "bundle-files-input", false]]) {
  const input = byId(picker);
  byId(action).addEventListener("click", () => input.click());
  input.addEventListener("change", () => {
    const selected = Array.from(input.files);
    input.value = "";
    if (selected.length) loadBundle(makeFormat => readSourceBundle(selected, folder, makeFormat));
  });
}
byId("view-problems").addEventListener("click", showProblems);
rootSelect.addEventListener("change", () => {
  setRoot(rootSelect.value);
  renderTree();
  sourceChanged();
  status("Root file set to " + project.root + ".");
});
for (const button of document.querySelectorAll("button[data-pane]")) {
  button.addEventListener("click", () => setPane(button.dataset.pane));
}
for (const button of document.querySelectorAll("button[data-output]")) {
  button.addEventListener("click", () => setOutput(button.dataset.output));
}
for (const button of fileDialog.querySelectorAll("[data-close-dialog]")) {
  button.addEventListener("click", () => fileDialog.close());
}
byId("new-file").addEventListener("click", () => beginFileDialog(null));
byId("rename-file").addEventListener("click", () => beginFileDialog(project.active));
byId("delete-file").addEventListener("click", confirmDelete);
byId("download-file").addEventListener("click", () => {
  fileMenu.open = false;
  download(project.active, new Blob([project.files.get(project.active)], {type: "text/plain;charset=utf-8"}));
});
byId("file-form").addEventListener("submit", addOrRename);
deleteDialog.addEventListener("close", deleteFile);
for (const [action, picker, folder] of [["import-files", "file-import", false], ["import-folder", "folder-import", true]]) {
  const input = byId(picker);
  byId(action).addEventListener("click", () => {
    fileMenu.open = false;
    input.click();
  });
  input.addEventListener("change", () => importFiles(input, folder));
}
document.addEventListener("click", event => {
  if (fileMenu.open && !fileMenu.contains(event.target)) fileMenu.open = false;
});
document.addEventListener("keydown", event => {
  if (event.key === "Escape" && fileMenu.open) {
    fileMenu.open = false;
    fileMenu.querySelector("summary").focus();
  }
  if (event.key === "Enter" && (event.ctrlKey || event.metaKey) && !document.querySelector("dialog[open]")) {
    event.preventDefault();
    void compile();
  }
});
window.addEventListener("pagehide", event => {
  if (unsaved || storageTimer) storeProject();
  if (!event.persisted) {
    if (pdf) URL.revokeObjectURL(pdf.url);
    engine?.dispose();
    analyzer?.dispose();
  }
});

renderProject();
storeProject();
scheduleAnalysis();
void probeEngine();
void compile();
if (restoreError) {
  showProjects();
  projectFeedback.textContent = restoreError.message;
}
