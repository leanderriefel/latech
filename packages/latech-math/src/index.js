import {compile, instantiate, slices, execute, binary, legacyResponse, uploadFont, attachedLength, viewOf} from "./wasm.js";

const adapterModule = await compile(new URL("adapter.wasm", import.meta.url));
const adapter = (await instantiate(adapterModule)).exports;
adapter.__wasm_call_ctors?.();
const encoder = new TextEncoder();

export class ParseError extends Error {
  constructor({message, code, notes = [], inputOffset = 0, span, localSpan, range, path, sourceMap}) {
    super(message);
    Object.assign(this, {name:"ParseError", code, notes, inputOffset, span, localSpan, range, path, sourceMap});
  }
  get inputSpan() {
    if (!this.span || this.span.start < this.inputOffset) return undefined;
    return {start:this.span.start - this.inputOffset, end:this.span.end - this.inputOffset};
  }
}

function unwrap(response) {
  if (response?.ok === true && Object.hasOwn(response, "result")) return response.result;
  if (response?.ok === false && response.error) throw new ParseError(response.error);
  throw new Error("Invalid Latech WASM response");
}

function adapt(call) {
  const response = slices(adapter, adapter.latech_adapter, call);
  if (response.error?.code === "type") throw new TypeError(response.error.message);
  return unwrap(response);
}

function localClock() {
  const now = new Date();
  return {year:now.getFullYear(), month:now.getMonth()+1, day:now.getDate(),
    time:now.getHours()*60+now.getMinutes(), second:now.getSeconds(), utcOffsetMinutes:-now.getTimezoneOffset()};
}

function stage(e, method, input) {
  const bytes = [], sizes = [], binaries = [];
  function part(value, allowText) {
    const text = allowText && typeof value === "string";
    if (text && /\p{Surrogate}/u.test(value)) return {invalidUnicode:true};
    const view = text ? encoder.encode(value) : value;
    if (!(view instanceof Uint8Array)) return {invalidBytes:true};
    const length = attachedLength(view);
    if (length < 0) return {invalidBytes:true};
    const source = viewOf(view, length);
    const saved = source.buffer === e.memory.buffer ? source.slice() : source;
    bytes.push(saved);
    sizes.push(length);
    return {part:bytes.length-1, byteLength:length, text};
  }
  if (!input || typeof input !== "object" || Array.isArray(input)) throw new TypeError("Options must be an object");
  const options = {...input};
  if (method.startsWith("compileSource") || method === "makeSourceFormat") {
    options.source = part(options.source, true);
    if (options.files !== undefined) {
      if (options.files === null || typeof options.files !== "object" || Array.isArray(options.files)) {
        throw new TypeError("files must be an object");
      }
      options.files = Object.fromEntries(Object.entries(options.files).map(([k,v]) => [k,part(v,true)]));
    }
  }
  if (options.format !== undefined) {
    if (options.format === null || typeof options.format !== "object" || Array.isArray(options.format)) {
      throw new TypeError("format must be an object");
    }
    const format = {...options.format};
    format.bytes = part(format.bytes, false);
    options.format = format;
  }
  if (options.binaryFiles !== undefined) {
    if (options.binaryFiles === null || typeof options.binaryFiles !== "object" || Array.isArray(options.binaryFiles)) {
      throw new TypeError("binaryFiles must be an object of Uint8Array values");
    }
    options.binaryFiles = Object.fromEntries(Object.entries(options.binaryFiles).map(([k,v]) => {
      const descriptor = part(v, false);
      binaries.push([k, descriptor.part]);
      return [k,descriptor];
    }));
  }
  return {options, bytes, sizes, binaries};
}

export class LatechMath {
  #native;
  #features;
  #fonts = new WeakMap();
  #busy = false;
  #disposed = false;

  constructor(instance) {
    const e = this.#native = instance.exports;
    const required = e.latech_dispatch ? ["blood_alloc","blood_free","latech_dispatch"] :
      ["latech_abi_version","latech_max_input_len","latech_input_begin","latech_input_ptr","latech_execute",
       "latech_output_ptr","latech_output_len","latech_binary_ptr","latech_binary_len","latech_reset"];
    if (!(e.memory instanceof WebAssembly.Memory) || required.some(name => typeof e[name] !== "function")) {
      throw new TypeError("WASM module does not expose the Latech ABI");
    }
    e.__wasm_call_ctors?.();
    if (e.latech_abi_version && e.latech_abi_version() !== 1) throw new Error("Unsupported Latech WASM ABI version");
    const has = key => e["latech_" + key + "_abi_version"]?.() === 1;
    this.supportsSourcePdf = has("source") && !!(e.latech_max_source_input_len && e.latech_source_input_begin && e.latech_source_input_ptr);
    for (const [name,key] of Object.entries({Dvi:"dvi", FormatCapture:"capture", FormatHandles:"format",
        CodeLimits:"code_limits", InputMode:"input_mode", Biber:"biber", Interaction:"interaction",
        CaptureInteraction:"capture_interaction", DvipsMaps:"dvips_maps"})) {
      this["supportsSource" + name] = this.supportsSourcePdf && has("source_" + key);
    }
    this.supportsSourceFormatHandles &&= !!e.latech_source_format_release;
    this.supportsCompilePdfSourceUpload = this.supportsSourcePdf && has("compile_pdf_source");
    this.#features = Object.freeze({...this, analysisProjection:has("analysis_projection")});
  }

  #run(action) {
    if (this.#disposed) throw new Error("This Latech engine has been disposed");
    if (this.#busy) throw new Error("A Latech instance cannot execute overlapping requests");
    this.#busy = true;
    try { return action(); }
    catch (error) {
      if (!(error instanceof WebAssembly.RuntimeError)) throw error;
      this.#disposed = true;
      throw new Error("The native Latech engine trapped. Create a new instance before continuing", {cause:error});
    } finally { this.#busy = false; }
  }

  #call(method, source, input = {}, retained) {
    return this.#run(() => {
      const e = this.#native;
      const data = stage(e, method, input);
      const {options} = data;
      if (options.font !== undefined) {
        const font = this.#fonts.get(options.font);
        if (!font || options.font.disposed) throw new TypeError("font must be a live font loaded by this Latech engine");
        options.font = font;
      }
      if (typeof source === "string" && /\p{Surrogate}/u.test(source)) throw new ParseError({code:"json",message:"Invalid Unicode in JSON input"});
      const plan = adapt({method, source, options, retained, clock:localClock(), features:this.#features});
      const response = execute(e, plan, data);
      if (method === "renderToString") {
        if (response.ok || (response.error?.code === "compile" && options.throwOnError === false)) {
          return adapt({method:"markup", source, options, result:response.result, error:response.error});
        }
      }
      const result = unwrap(response);
      if (plan.binary) result[plan.binary] = binary(e, response, plan.binary);
      if (method === "analyze" && !plan.projected && (options.includeNodes === false || options.includeSymbols === false)) {
        return adapt({method:"analysis", options, result});
      }
      return result;
    });
  }

  renderMath(source, options) { return this.#call("renderMath",source,options); }
  renderToString(source, options) { return this.#call("renderToString",source,options); }
  render(source, element, options) {
    if (!element || typeof element !== "object" || !("innerHTML" in element)) throw new TypeError("element must be a DOM element");
    element.innerHTML = this.renderToString(source, options);
  }
  analyze(source, options) { return this.#call("analyze",source,options); }
  compilePdf(source, options) { return this.#call("compilePdf",source,options); }
  rasterizeGlyph(source, options) { return this.#call("rasterizeGlyph",source,options); }
  rasterizeMath(source, options) { return this.#call("rasterizeMath",source,options); }

  makeSourceFormat(request) {
    if (!this.supportsSourceFormatCapture) throw new ParseError({code:"sourceFormatCaptureUnavailable",message:"This Latech WASM module cannot capture source formats"});
    return {diagnostics:0, codeLimits:"native", ...this.#call("makeSourceFormat",undefined,request)};
  }
  compileSourcePdf(request) { return this.#job("Pdf",request); }
  compileSourceDvi(request) { return this.#job("Dvi",request); }
  #job(kind, request, retained) {
    if (!this["supportsSource" + kind]) throw new ParseError({code:"source" + kind + "Unavailable",message:"This Latech WASM module does not support source-format " + kind.toUpperCase() + " compilation"});
    return this.#call("compileSource" + kind,undefined,request,retained);
  }

  #handle(release, id, fields) {
    const engine = this;
    let released = false;
    return Object.freeze({...fields,
      get disposed() { return released || engine.#disposed; },
      dispose() {
        if (!released && !engine.#disposed) engine.#run(() => { release(id); unwrap(legacyResponse(engine.#native)); });
        released = true;
      },
    });
  }
  loadSourceFormat(format) {
    if (!this.supportsSourceFormatHandles) throw new ParseError({code:"sourceFormatUnavailable",message:"This Latech WASM module does not support retained source formats"});
    if (this.#disposed) throw new Error("This Latech engine has been disposed");
    if (this.#busy) throw new Error("A Latech instance cannot execute overlapping requests");
    if (format === null || typeof format !== "object" || Array.isArray(format)) throw new TypeError("format must be an object");
    const input = {...format};
    const pathText = input.path;
    const bytes = input.bytes;
    const byteLength = bytes instanceof Uint8Array ? attachedLength(bytes) : -1;
    const {id} = this.#call("loadSourceFormat",undefined,{format:input});
    const release = () => {
      try {
        this.#native.latech_source_format_release(id);
        legacyResponse(this.#native);
      } catch {}
    };
    let path;
    try { path = adapt({method:"virtualPath",source:pathText}); }
    catch (error) { release(); throw error; }
    if (byteLength < 0) { release(); throw new TypeError("Expected a Uint8Array"); }
    const job = (kind, request) => {
      if (handle.disposed) throw new ParseError({code:"formatHandle",message:"This source format has been released"});
      return this.#job(kind,request,{id,path,byteLength});
    };
    const handle = this.#handle(this.#native.latech_source_format_release,id,{path,byteLength,
      compileSourcePdf:request => job("Pdf",request), compileSourceDvi:request => job("Dvi",request)});
    return handle;
  }
  loadFont(bytes) {
    const {id,...fields} = this.#run(() => unwrap(uploadFont(this.#native,bytes)));
    const font = this.#handle(this.#native.latech_font_release,id,fields);
    this.#fonts.set(font,id);
    return font;
  }
  dispose() {
    if (this.#busy) throw new Error("Cannot dispose an executing Latech instance");
    if (!this.#disposed) this.#native.latech_reset?.();
    this.#disposed = true;
  }
}

export async function createLatechMath(source = new URL("../latech_wasm.wasm",import.meta.url)) {
  return new LatechMath(await instantiate(source));
}
export function createLatechRenderer(source = new URL("../latech_math.wasm",import.meta.url)) { return createLatechMath(source); }
export function createLatechAnalyzer(source = adapterModule) { return createLatechMath(source); }
let engine;
export async function init(source) {
  const next = await createLatechMath(source);
  engine?.dispose();
  return engine = next;
}
function forward(name) {
  return (...args) => {
    if (!engine) throw new Error("Call await init() before using the module-level Latech API");
    return engine[name](...args);
  };
}
export const render = forward("render");
export const renderMath = forward("renderMath");
export const renderToString = forward("renderToString");
export const compilePdf = forward("compilePdf");
export const compileSourcePdf = forward("compileSourcePdf");
export const compileSourceDvi = forward("compileSourceDvi");
export const makeSourceFormat = forward("makeSourceFormat");
export const loadSourceFormat = forward("loadSourceFormat");
export const analyze = forward("analyze");
export const rasterizeMath = forward("rasterizeMath");
export const rasterizeGlyph = forward("rasterizeGlyph");
export const loadFont = forward("loadFont");
