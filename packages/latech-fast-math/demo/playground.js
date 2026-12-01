const sourceInput = document.querySelector("#tex-source");
const exampleButtons = document.querySelectorAll("[data-example]");
const layoutOptions = document.querySelectorAll("[name='math-layout']");
const equation = document.querySelector("#equation");
const previewMessage = document.querySelector("#preview-message");
const renderTime = document.querySelector("#render-time");
const editorHint = document.querySelector("#editor-hint");
const editorError = document.querySelector("#editor-error");
const sourceError = document.querySelector("#source-error");
const goToError = document.querySelector("#go-to-error");
const editorAnnouncement = document.querySelector("#editor-announcement");
const copyMarkup = document.querySelector("#copy-markup");
const markupCode = document.querySelector("#markup-code");
const copyStatus = document.querySelector("#copy-status");

const examples = {
  quadratic: sourceInput.defaultValue,
  euler: String.raw`e^{i\pi} + 1 = 0`,
  integral: String.raw`\int_0^1 x^2\,\mathrm{d}x = \frac{1}{3}`,
  series: String.raw`\sum_{n=1}^{\infty} \frac{1}{n^2} = \frac{\pi^2}{6}`,
  limit: String.raw`\lim_{x \to 0} \frac{\sin x}{x} = 1`,
};
const emptyMarkup = markupCode.textContent;

let renderer;
let renderedMarkup = "";
let errorOffset = null;
let pendingFrame = null;

function showMarkup(markup) {
  if (markup === renderedMarkup) return;

  renderedMarkup = markup;
  equation.innerHTML = markup;
  markupCode.textContent = markup || emptyMarkup;
  copyMarkup.disabled = !markup;
  copyStatus.textContent = "";
}

function showEditorError(message, position = null) {
  errorOffset = position;
  let description = message;
  if (position !== null) {
    const precedingLines = sourceInput.value.slice(0, position).split("\n");
    const line = precedingLines.length;
    const column = Array.from(precedingLines.at(-1)).length + 1;
    description = `Line ${line}, column ${column} · ${message}`;
  }

  editorHint.hidden = Boolean(message);
  editorError.hidden = !message;
  goToError.hidden = position === null;
  sourceInput.setAttribute("aria-invalid", String(Boolean(message)));
  if (sourceError.textContent !== description) {
    sourceError.textContent = description;
    editorAnnouncement.textContent = description || "TeX error cleared.";
  }
}

function showPlaceholder(message) {
  showMarkup("");
  equation.hidden = true;
  previewMessage.hidden = false;
  previewMessage.textContent = message;
  renderTime.textContent = "—";
}

function renderExpression() {
  pendingFrame = null;
  if (!renderer) return;

  const source = sourceInput.value;
  for (const button of exampleButtons) {
    if (source === examples[button.dataset.example]) {
      button.setAttribute("aria-current", "true");
    } else {
      button.removeAttribute("aria-current");
    }
  }
  if (!source.trim()) {
    showEditorError("");
    showPlaceholder("Your equation will appear here.");
    return;
  }

  const displayMode = document.querySelector("[name='math-layout']:checked").value === "display";
  try {
    const started = performance.now();
    const markup = renderer.renderToString(source, { displayMode });
    const elapsed = performance.now() - started;
    showMarkup(markup);
    showEditorError("");
    equation.hidden = false;
    previewMessage.hidden = true;
    renderTime.textContent = elapsed < 0.01 ? "< 0.01 ms" : `${elapsed.toFixed(2)} ms`;
  } catch (error) {
    showPlaceholder("Edit the TeX source to update the preview.");
    if (error instanceof renderer.ParseError) {
      const position = Math.max(0, Math.min(error.position, source.length));
      showEditorError(error.message, position);
    } else {
      showEditorError(error instanceof Error ? error.message : String(error));
    }
  }
}

function scheduleRender() {
  if (pendingFrame === null) pendingFrame = requestAnimationFrame(renderExpression);
}

sourceInput.addEventListener("input", (event) => {
  if (!event.isComposing) scheduleRender();
});
sourceInput.addEventListener("compositionend", scheduleRender);

for (const button of exampleButtons) {
  button.addEventListener("click", () => {
    sourceInput.value = examples[button.dataset.example];
    scheduleRender();
  });
}
for (const option of layoutOptions) {
  option.addEventListener("change", scheduleRender);
}

goToError.addEventListener("click", () => {
  sourceInput.focus();
  sourceInput.setSelectionRange(errorOffset, errorOffset);
});

copyMarkup.addEventListener("click", async () => {
  const markup = renderedMarkup;
  try {
    await navigator.clipboard.writeText(markup);
    if (renderedMarkup === markup) copyStatus.textContent = "Copied.";
  } catch {
    if (renderedMarkup === markup) {
      copyStatus.textContent = "Clipboard unavailable. Select and copy the markup below.";
    }
  }
});

try {
  renderer = await import("../dist/index.js");
  scheduleRender();
} catch (error) {
  console.error(error);
  showPlaceholder("Build the fast math package to load the renderer.");
}
