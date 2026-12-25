let workbench, checkSourceCapture, checkSourceFormat, checkSourcePayload, RequestError;
let createLatechMath, createLatechAnalyzer, createLatechRenderer, ParseError;
let loading;

async function initialize() {
  const [core, adapter] = await Promise.all([
    import("./source-request.js"), import("../../latech-math/dist/index.js"),
  ]);
  ({workbench, checkSourceCapture, checkSourceFormat, checkSourcePayload, RequestError} = core);
  ({createLatechMath, createLatechAnalyzer, createLatechRenderer, ParseError} = adapter);
}

const ready = {id:"latech-wasm", label:"Latech WASM", state:"ready"};
const unavailable = {...ready,state:"unavailable"};
let engine, analyzer, renderer, retained, sequence = 0;

async function load({analysis,method}) {
  if (analysis) {
    const dedicated = await (analyzer ??= createLatechAnalyzer().catch(() => undefined));
    if (dedicated) return dedicated;
  }
  if (method === "renderMath") {
    const dedicated = await (renderer ??= createLatechRenderer().catch(() => undefined));
    if (dedicated) return dedicated;
  }
  return engine ??= createLatechMath();
}

function validate(message) {
  const {id,type,path,source,files,includeNodes,displayMode,formatId,request,format} = message ?? {};
  if (type === "make-source-format") checkSourceCapture(request);
  if (type === "compile-source") checkSourcePayload(request);
  if (type === "load-source-format") checkSourceFormat(format);
  if (type === "compile-source-with-format") checkSourcePayload(request,retained?.snapshot.byteLength ?? 0);
  return workbench("job", {
    id, type, path:request?.path ?? format?.path ?? path, source, files, includeNodes, displayMode,
    formatId, retainedId:retained?.id,
  });
}

async function run(api, job, message) {
  const {type,source,files,displayMode,request,format} = message;
  const {method,path,includeNodes} = job;
  if (type === "probe") {
    const {supportsSourcePdf,supportsSourceFormatHandles,supportsSourceFormatCapture} = api;
    return {backend:ready,supportsSourcePdf,supportsSourceFormatHandles,supportsSourceFormatCapture};
  }
  if (type === "make-source-format") return api.makeSourceFormat(request);
  if (type === "load-source-format") {
    const bytes = format.file ? new Uint8Array(await format.file.arrayBuffer()) : format.bytes;
    const snapshot = api.loadSourceFormat({path,bytes});
    retained = {id:++sequence,snapshot};
    return {formatId:sequence,path:snapshot.path,byteLength:snapshot.byteLength};
  }
  if (type === "release-source-format") {
    retained.snapshot.dispose();
    retained = undefined;
    return null;
  }
  if (type === "references") {
    const summaries = Object.create(null);
    for (const name of job.paths) {
      try {
        const {symbols} = api.analyze(files[name],{includeNodes:false});
        summaries[name] = workbench("summary",{source:files[name],symbols});
      } catch (error) { if (!(error instanceof ParseError)) throw error; }
    }
    return {summaries,backend:ready};
  }
  if (job.analysis) {
    const analysis = api.analyze(source,{includeNodes});
    const diagnostics = workbench("diagnostics",{path,diagnostics:analysis.diagnostics});
    const result = {path,diagnostics,backend:ready};
    if (type === "analyze") {
      if (!includeNodes) delete analysis.nodes;
      return {...analysis,...result};
    }
    if (diagnostics.some(d => d.code === "L0011")) {
      const {references,...summary} = workbench("summary",{source,symbols:analysis.symbols,includeReferences:true});
      return {...result,summary,references};
    }
    return result;
  }
  const compiler = job.retained ? retained.snapshot : api;
  const result = method === "compileSourcePdf" ? compiler[method](request)
    : api[method](source,type === "math" ? {displayMode} : {path,files});
  if (method === "compileSourcePdf") {
    result.profile = {mode:"source-format",formatPath:request.format?.path ?? compiler.path,backend:request.backend ?? "native"};
    result.diagnosticCount = result.diagnostics;
  }
  const diagnostics = workbench("diagnostics",{path,warnings:result.sourceMap?.warnings,
    bibliography:result.bibliography?.warnings,blg:result.bibliography?.blg?.path});
  return {...result,path,diagnostics,backend:ready};
}

function reject(id, code, message, details) {
  self.postMessage({id,ok:false,error:{code,message,...details}});
}

async function respond(message) {
  const id = message?.id ?? null;
  let job, api;
  try {
    await (loading ??= initialize());
  } catch (error) {
    loading = undefined;
    return reject(id,"wasmUnavailable",error.message,{backend:unavailable});
  }
  try {
    job = validate(message);
    api = await load(job);
    const result = await run(api,job,message);
    const data = result?.pdf ?? result?.bytes;
    self.postMessage({id,ok:true,result},data ? [data.buffer] : []);
  } catch (error) {
    const {code,message:reason} = error;
    if (error instanceof ParseError) {
      const {sourceMap,...item} = error;
      const errorPath = code === "format" ? message.request?.format?.path : undefined;
      const diagnostics = workbench("diagnostics",{path:job.path,errorPath,error:{...item,message:reason},warnings:sourceMap?.warnings});
      return reject(id,code,reason,{diagnostics,sourceMap,backend:ready});
    }
    if (!job || error instanceof RequestError || (api && error instanceof TypeError)) {
      return reject(code === "requestId" ? null : id, code === "requestId" ? "request" : code ?? "request",reason,api && {backend:ready});
    }
    if (job.analysis) analyzer = undefined;
    if (job.method === "renderMath") renderer = undefined;
    if (api === await engine?.catch(() => undefined) || !api) {
      engine = undefined;
      retained = undefined;
    }
    reject(id,api ? "wasmExecution" : "wasmUnavailable",reason,{backend:unavailable});
  }
}

// Register synchronously. A worker can receive its first job while its WASM modules still load.
// Serialize jobs so a release cannot overtake an asynchronous Blob read.
let queue = Promise.resolve();
self.addEventListener("message",({data}) => { queue = queue.then(() => respond(data),() => respond(data)); });
self.addEventListener("messageerror",() => reject(null,"workerProtocol","The engine worker could not read the request"));
