import {attachEditor} from "./ui/editor.js";
import {icon, installIcons} from "./ui/icons.js";
import {updateBuild, updatePreview, updateProblems} from "./ui/panels.js";
import {activeExample, canonicalPath, checkPathAvailable, examples, fileName, fileTree, openProject, saveProject} from "./ui/project.js";

const byId = id => document.getElementById(id);
const rootSelect = byId("root-file");
const compileButton = byId("compile");
const fileMenu = byId("file-menu");
const examplesDialog = byId("examples-dialog");
const fileDialog = byId("file-dialog");
const deleteDialog = byId("delete-dialog");
const filePath = byId("file-path");
const sourceExtensions = /\.(?:tex|sty|cls|bib|ltx|def|cfg|clo|bst|txt|fd|dtx|ins)$/i;
const articleProfile = "Browser article";

let project = openProject(activeExample());
const collapsedFolders = new Set();
let workerModule;
let engine;
let backend;
let build = null;
let pdf = null;
let revision = 0;
let buildRequest = 0;
let analysisRequest = 0;
let analysisTimer;
let storageTimer;
let analysis = {diagnostics: [], pending: false, error: false};
let compilerDiagnostics = [];
let renamingPath = null;
let deletingPath = null;

const editor = attachEditor(source => {
  project.files.set(project.active, source);
  sourceChanged();
});

function status(message, error = false) {
  const element = byId("status-message");
  if (element.textContent !== message) element.textContent = message;
  element.dataset.tone = error ? "error" : "neutral";
}

function setEngineState(value) {
  if (value) backend = value;
  const name = byId("engine-status");
  name.textContent = backend?.state === "ready" ? "Article profile · WebAssembly" :
    backend?.state === "unavailable" ? "Engine unavailable" : "Starting WebAssembly…";
}

async function request(type, payload) {
  workerModule ??= import("./engine/client.js");
  const {createEngineClient} = await workerModule;
  engine ??= createEngineClient();
  return engine.request(type, payload);
}

function storeProject() {
  clearTimeout(storageTimer);
  byId("storage-status").textContent = saveProject(project) ? "Saved in this browser" : "Browser storage unavailable";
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
    project.active = path;
    if (!project.tabs.includes(path)) project.tabs.push(path);
    renderProject();
    scheduleAnalysis();
    storeProject();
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
    storeProject();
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
  select.title = path;
  if (path === project.active) select.setAttribute("aria-current", "true");
  select.append(fileIcon(path), textNode("span", name, "tree-name"));
  if (path === project.root) select.append(textNode("span", "Root", "root-marker"));
  select.addEventListener("click", () => openFile(path, true));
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

function renderProject() {
  byId("project-name").textContent = project.name;
  byId("file-count").textContent = project.files.size + (project.files.size === 1 ? " file" : " files");
  byId("file-tree").replaceChildren(treeList(fileTree(project.files)));
  byId("active-path").textContent = project.active;
  byId("active-path").title = project.active;
  byId("delete-file").disabled = project.files.size < 2;
  const options = Array.from(project.files.keys()).sort().map(path => new Option(path, path));
  rootSelect.replaceChildren(...options);
  rootSelect.value = project.root;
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

function scheduleAnalysis() {
  const id = ++analysisRequest;
  const current = project;
  const path = project.active;
  const source = project.files.get(path);
  analysis = {diagnostics: [], pending: true, error: false};
  renderProblems();
  clearTimeout(analysisTimer);
  analysisTimer = setTimeout(async () => {
    try {
      const result = await request("analyze", {source, path});
      if (analysisRequest !== id || project !== current) return;
      setEngineState(result.backend);
      analysis = {
        diagnostics: result.diagnostics.map(item => ({...item, path: item.path ?? path, kind: "Editor"})),
        pending: false,
        error: false,
      };
    } catch (error) {
      if (analysisRequest !== id || project !== current) return;
      setEngineState(error.backend);
      analysis = {diagnostics: [], pending: false, error: true};
    }
    renderProblems();
  }, 260);
}

function renderBuild() {
  const waiting = build?.status === "working";
  compileButton.disabled = waiting;
  byId("compile-label").textContent = waiting ? "Compiling…" : "Compile PDF";
  let state = "idle";
  if (waiting) state = "working";
  else if (build?.status === "failed" && build.revision === revision) state = "failed";
  else if (pdf?.revision === revision) state = "ready";
  else if (pdf || revision) state = "stale";
  updatePreview(pdf, state);
  updateBuild(build, project, openFile);
}

function sourceChanged() {
  revision++;
  compilerDiagnostics = [];
  saveSoon();
  scheduleAnalysis();
  renderBuild();
  if (build?.status !== "working") status("Source changed. Compile to update the PDF.");
}

function replacePdf(output, path) {
  if (!(output.pdf instanceof Uint8Array) || output.pdf.length === 0) throw new Error("The compiler did not return a PDF.");
  const previous = pdf;
  const url = URL.createObjectURL(new Blob([output.pdf], {type: "application/pdf"}));
  pdf = {url, revision, path, bytes: output.pdf.length, pageCount: output.pageCount};
  if (previous) URL.revokeObjectURL(previous.url);
}

async function compile() {
  if (build?.status === "working") return;
  const id = ++buildRequest;
  const path = project.root;
  const source = project.files.get(path);
  const files = Object.fromEntries(Array.from(project.files).filter(([filename]) => filename !== path));
  const submitted = revision;
  const start = performance.now();
  build = {status: "working", path, revision: submitted, profile: articleProfile, backend};
  compilerDiagnostics = [];
  renderBuild();
  renderProblems();
  status("Compiling " + path + "…");
  try {
    const result = await request("compile", {source, path, files});
    if (id !== buildRequest) return;
    setEngineState(result.backend);
    if (submitted === revision) {
      replacePdf(result, path);
      compilerDiagnostics = (result.diagnostics ?? []).map(item => ({...item, kind: "Compiler"}));
      build = {...build, status: "compiled", elapsed: performance.now() - start, backend, sourceMap: result.sourceMap};
      status("Compiled " + path + ".");
    } else {
      build = {...build, status: "obsolete", elapsed: performance.now() - start, backend};
      status("Source changed during compilation. Compile again to update the PDF.");
    }
  } catch (error) {
    if (id !== buildRequest) return;
    setEngineState(error.backend ?? {label: "Latech WASM", state: backend?.state ?? "unavailable"});
    if (submitted === revision) {
      const diagnostics = error.diagnostics?.length ? error.diagnostics : [{message: error.message, code: error.code, severity: "error"}];
      compilerDiagnostics = diagnostics.map(item => ({...item, kind: "Compiler"}));
      build = {...build, status: "failed", elapsed: performance.now() - start, backend, sourceMap: error.sourceMap};
      setOutput("problems");
      status("Build failed. See Problems for details.", true);
    } else {
      build = {...build, status: "obsolete", elapsed: performance.now() - start, backend};
      status("Source changed during compilation. Compile again to update the PDF.");
    }
  }
  renderProblems();
  renderBuild();
}

function selectExample(example) {
  examplesDialog.close();
  if (project.id === example.id) return;
  storeProject();
  project = openProject(example);
  revision = 0;
  ++buildRequest;
  build = null;
  compilerDiagnostics = [];
  if (pdf) URL.revokeObjectURL(pdf.url);
  pdf = null;
  collapsedFolders.clear();
  editor.reset();
  setPane("source");
  setOutput("problems");
  renderProject();
  storeProject();
  scheduleAnalysis();
  void compile();
}

function showExamples() {
  const choices = examples.map(example => {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "example-choice";
    const current = example.id === project.id;
    if (current) button.setAttribute("aria-current", "true");
    const description = document.createElement("span");
    description.append(textNode("strong", example.name), textNode("small", example.description));
    button.append(icon("paper"), description, icon(current ? "check" : "next"));
    button.addEventListener("click", () => selectExample(example));
    return button;
  });
  byId("examples-list").replaceChildren(...choices);
  examplesDialog.showModal();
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
    checkPathAvailable(project.files, path, renamingPath);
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
    if (project.root === renamingPath) project.root = path;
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
  project.tabs = project.tabs.filter(tab => tab !== deletingPath);
  if (deletingRoot) {
    const remaining = Array.from(project.files.keys());
    project.root = remaining.find(path => /\.(?:tex|ltx)$/i.test(path)) ?? remaining[0];
  }
  project.active = project.tabs.at(-1) ?? project.root;
  if (!project.tabs.length) project.tabs.push(project.active);
  renderProject();
  sourceChanged();
  if (deletingRoot) status("Root file changed to " + project.root + ".");
  byId("file-menu").querySelector("summary").focus();
}

function downloadSource() {
  fileMenu.open = false;
  const link = document.createElement("a");
  const url = URL.createObjectURL(new Blob([project.files.get(project.active)], {type: "text/plain;charset=utf-8"}));
  link.href = url;
  link.download = fileName(project.active);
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
    for (const [path, content] of imported) {
      try {
        checkPathAvailable(files, path);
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
byId("open-examples").addEventListener("click", showExamples);
compileButton.addEventListener("click", compile);
byId("view-problems").addEventListener("click", showProblems);
rootSelect.addEventListener("change", () => {
  project.root = rootSelect.value;
  byId("file-tree").replaceChildren(treeList(fileTree(project.files)));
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
byId("download-file").addEventListener("click", downloadSource);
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
  storeProject();
  if (!event.persisted) {
    if (pdf) URL.revokeObjectURL(pdf.url);
    engine?.dispose();
  }
});

renderProject();
storeProject();
scheduleAnalysis();
void compile();
