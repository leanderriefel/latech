import {instantiate, slices, withInput} from "../../latech-math/dist/wasm.js";

const core = (await instantiate(new URL("../workbench.wasm", import.meta.url))).exports;
core.__wasm_call_ctors?.();

export class RequestError extends Error {
  constructor(code, message) {
    super(message);
    this.code = code;
  }
}

export function workbench(action, input = {}) {
  const reply = slices(core, core.latech_workbench, {...input,action}, 128 * 1024 * 1024);
  if (!reply.ok) throw new RequestError(reply.error.code, reply.error.message);
  return reply.result;
}

export const rootHint = data => withInput(core, new Uint8Array(data), core.latech_root_hint);

const limits = workbench("limits");
export const MAX_PROJECT_BYTES = limits.project;
export const REFERENCE_BATCH = limits.batch;
export const MAX_SOURCE_BYTES = limits.source;
export const MAX_RETAINED_FORMAT_BYTES = limits.format;
export const checkSourcePasses = ({rerun,maxPasses,bibtex,biber}) => workbench("passes",{options:{rerun,maxPasses,bibtex,biber}});
export const checkCaptureFields = options => workbench("capture",{options:Object.fromEntries(Object.keys(options).map(k => [k,true]))});

function record(value, label) {
  if (!value || typeof value !== "object" || ![Object.prototype, null].includes(Object.getPrototypeOf(value))) {
    throw new RequestError("request",label + " must be an object");
  }
  return value;
}

// Structured cloning copies each complete backing buffer once, even for subarrays.
function sizes() {
  const seen = new Set();
  const total = {size:0,backing:0};
  function add(data, text = false) {
    if (text && typeof data === "string") {
      total.size += data.length;
      total.backing += data.length;
    } else {
      if (!(data instanceof Uint8Array) || !(data.buffer instanceof ArrayBuffer)) {
        throw new RequestError("request",text ? "Expected text or an unshared Uint8Array" : "Expected an unshared Uint8Array");
      }
      total.size += data.byteLength;
      if (!seen.has(data.buffer)) total.backing += data.buffer.byteLength;
      seen.add(data.buffer);
    }
  }
  return {total,add};
}

export function checkSourceFormat(format) {
  record(format, "format");
  const {path:formatPath, file, bytes} = format;
  if (typeof formatPath !== "string" || Object.keys(format).length !== 2) throw new RequestError("request","A format requires a path and file or bytes");
  if (file instanceof Blob) return workbench("budget",{type:"load",formatPath,blob:true,size:file.size,backing:0});
  const {total,add} = sizes();
  add(bytes);
  workbench("budget",{type:"load",formatPath,...total});
}

function checkInputs(request, retained, capture) {
  record(request, "Source job");
  const {source, files = {}, binaryFiles = {}, format, path, outputPath} = request;
  const {total,add} = sizes();
  if (capture) checkCaptureFields(request);
  else {
    checkSourcePasses(request);
    if (retained === undefined) {
      checkSourceFormat(format);
      add(format.bytes);
    } else if (Object.hasOwn(request,"format")) throw new RequestError("request","A retained-format job must omit format bytes");
  }
  add(source,true);
  const sources = Object.values(record(files,"files"));
  const binaries = Object.values(record(binaryFiles,"binaryFiles"));
  for (const data of sources) add(data,true);
  for (const data of binaries) add(data);
  workbench("budget",{...total,retained,count:sources.length+binaries.length,path,outputPath,formatPath:format?.path});
}
export const checkSourcePayload = (request,retained) => checkInputs(request,retained,false);
export const checkSourceCapture = request => checkInputs(request,undefined,true);
