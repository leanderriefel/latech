import {icon} from "./icons.js";
import {fileName} from "./project.js";

const byId = id => document.getElementById(id);

function node(tag, className, text) {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

function locationText(diagnostic) {
  const start = diagnostic.range?.start;
  const position = start ? (start.line + 1) + ":" + (start.character + 1) : "";
  const path = position && diagnostic.path ? diagnostic.path + ":" + position : diagnostic.path;
  return [path, diagnostic.kind, diagnostic.code].filter(Boolean).join(" · ");
}

function diagnosticRow(diagnostic, project, navigate, related = false) {
  const available = project.files.has(diagnostic.path) &&
    (diagnostic.range != null || diagnostic.localSpan != null);
  const row = node(available ? "button" : "div", related ? "diagnostic diagnostic-related" : "diagnostic");
  if (available) {
    row.type = "button";
    row.addEventListener("click", () => navigate(diagnostic));
  }
  row.dataset.severity = diagnostic.severity;
  const mark = diagnostic.severity === "warning" ? "warning" : "alert";
  row.appendChild(icon(related ? "arrow" : mark));
  if (!related) row.append(node("span", "visually-hidden", diagnostic.severity + " "));
  const content = node("span", "diagnostic-content");
  content.append(node("span", "diagnostic-message", diagnostic.message));
  const location = locationText(diagnostic);
  if (location) content.append(node("span", "diagnostic-location", location));
  row.append(content);
  return row;
}

export function updateProblems(diagnostics, project, navigate, pending, analysisError) {
  const count = byId("problem-count");
  count.dataset.error = diagnostics.some(item => item.severity === "error");
  count.textContent = diagnostics.length;
  const panel = byId("problems");
  if (!diagnostics.length) {
    const text = pending ? "Checking editor source…" : analysisError ? "Editor analysis unavailable." : "No problems reported.";
    const state = node("p", "output-empty");
    state.append(icon(pending ? "code" : analysisError ? "alert" : "check"), text);
    panel.replaceChildren(state);
    return;
  }
  const list = node("ul", "diagnostic-list");
  for (const diagnostic of diagnostics) {
    const item = node("li");
    item.append(diagnosticRow(diagnostic, project, navigate));
    for (const note of diagnostic.notes ?? []) {
      item.append(diagnosticRow({...note, kind: "Related source"}, project, navigate, true));
    }
    list.append(item);
  }
  panel.replaceChildren(list);
}

export function updateBuild(build, project, openFile) {
  const panel = byId("build-details");
  if (!build) {
    panel.replaceChildren(node("p", "output-empty", "Compile the root file to see build details."));
    return;
  }
  const states = {
    working: "Compiling",
    compiled: "Succeeded",
    failed: "Failed",
    obsolete: "Source changed during compilation",
  };
  const retained = build.retainedCount ?? 0;
  const managed = retained === 1 ? "1 file retained" : retained + " files retained";
  const journal = build.journalLimited ? "Job limit reached. " + managed : retained ? managed : "";
  const info = node("dl", "build-overview");
  const fields = [
    ["Status", states[build.status]],
    ["Root", build.path],
    ["Profile", build.profile],
    ["Format", build.format],
    ["PDF driver", build.driver],
    ["TeX input mode", build.inputMode],
    ["TeX passes", build.passCount],
    ["Managed outputs", journal],
    ["Engine", build.backend?.label],
    ["Duration", build.elapsed != null ? Math.round(build.elapsed) + " ms" : ""],
  ];
  for (const [label, value] of fields) {
    if (!value) continue;
    const field = node("div", "build-field");
    field.append(node("dt", "", label), node("dd", "", value));
    info.append(field);
  }
  const entries = build.sourceMap?.sources ?? [];
  const generatedFiles = [...(build.sourceMap?.generatedFiles ?? [])];
  if (build.bibliography) generatedFiles.push(build.bibliography.bbl, build.bibliography.blg);
  const generatedPaths = new Set(generatedFiles.map(file => file.path));
  const mainSource = build.sourceMap?.mainSource ?? 0;
  const paths = new Set(entries.slice(mainSource).map(source => source.path).filter(path => !generatedPaths.has(path)));
  const sources = node("ul", "build-files");
  for (const path of paths) {
    const item = node("li");
    const editable = project.files.has(path);
    const entry = node(editable ? "button" : "span", "build-file");
    if (editable) {
      entry.type = "button";
      entry.addEventListener("click", () => openFile(path, true));
    }
    entry.append(icon("code"), path);
    item.append(entry);
    sources.append(item);
  }
  for (const generated of generatedFiles) {
    const item = node("li", "build-file");
    item.append(icon("paper"), generated.path + " · generated");
    sources.append(item);
  }
  panel.replaceChildren(info, sources);
  if (build.bibliography) {
    const log = node("details", "build-disclosure");
    log.append(node("summary", "", "BibTeX log"), node("pre", "", build.bibliography.blg.text));
    panel.append(log);
  }
  if (mainSource > 0) {
    const inherited = node("details", "build-disclosure");
    inherited.append(node("summary", "", "Saved format inputs (" + mainSource + ")"));
    const saved = node("ul", "build-files");
    for (const source of entries.slice(0, mainSource)) {
      const item = node("li", "build-file");
      item.append(icon("code"), source.path);
      saved.append(item);
    }
    inherited.append(saved);
    panel.append(inherited);
  }
  if (build.texOutput?.length) {
    const output = node("details", "build-disclosure");
    output.append(node("summary", "", "TeX output (" + build.texOutput.length + ")"),
      node("pre", "", build.texOutput.join("\n")));
    panel.append(output);
  }
  const logMessages = build.sourceMap?.logMessages ?? [];
  if (logMessages.length) {
    const log = node("details", "build-disclosure");
    const transcript = node("pre", "");
    log.append(node("summary", "", "TeX log (" + logMessages.length + ")"), transcript);
    log.addEventListener("toggle", () => {
      if (!log.open || transcript.hasChildNodes()) return;
      transcript.textContent = logMessages.map(message => {
        const location = locationText(message);
        return location ? location + ": " + message.message : message.message;
      }).join("\n");
    });
    panel.append(log);
  }
}

function pdfLink(element, href) {
  if (href) {
    element.href = href;
    element.removeAttribute("aria-disabled");
  } else {
    element.removeAttribute("href");
    element.setAttribute("aria-disabled", "true");
  }
}

export function updatePreview(pdf, status, blocked) {
  const state = byId("preview-state");
  state.dataset.state = status;
  const labels = {
    working: pdf ? "Compiling · previous PDF" : "Compiling…",
    ready: "Up to date",
    rerun: "Compile again",
    stale: pdf ? "Out of date" : "Needs a build",
    failed: pdf ? "Failed · previous PDF" : "Build failed",
    idle: "Waiting for a build",
  };
  byId("preview-label").textContent = blocked ? "Setup required" : labels[status];
  byId("pdf-metadata").textContent = pdf ?
    (pdf.pageCount === 1 ? "1 page" : pdf.pageCount + " pages") + " · " + (pdf.bytes / 1024).toFixed(1) + " KiB" : "";
  pdfLink(byId("open-pdf"), pdf?.url);
  const download = byId("download-pdf");
  pdfLink(download, pdf?.url);
  if (pdf) {
    const stem = fileName(pdf.path).replace(/\.[^.]+$/, "");
    download.download = (stem || "document") + ".pdf";
  }

  const frame = byId("preview-frame");
  const embed = pdf && navigator.pdfViewerEnabled !== false;
  frame.hidden = !embed;
  if (embed) {
    const target = pdf.url + "#toolbar=0&navpanes=0&view=FitH";
    if (frame.getAttribute("src") !== target) frame.src = target;
  } else {
    frame.removeAttribute("src");
  }
  byId("pdf-surface").setAttribute("aria-busy", status === "working");
  byId("preview-placeholder").hidden = Boolean(embed);
  byId("view-problems").hidden = status !== "failed" || Boolean(pdf);
  const message = {
    working: ["Compiling the project", "The PDF will appear here when the build finishes."],
    stale: ["Source changed", "Compile the root file to update the PDF."],
    failed: ["No PDF was produced", "Open Problems for the compiler message and source location."],
    idle: ["No PDF yet", "Compile the root file to preview it here."],
  };
  const [heading, text] = blocked ? [blocked.heading, ""] : pdf ?
    ["PDF ready", "Use the open or download button to view this PDF."] : message[status] ?? message.idle;
  byId("placeholder-heading").textContent = heading;
  byId("placeholder-text").textContent = text;
  byId("placeholder-text").hidden = !text;
}
