import { checkSourcePayload, RequestError } from "./source-request.js";

export class EngineRequestError extends Error {
  constructor({ message, code, diagnostics = [], sourceMap, backend }, options) {
    super(message, options);
    this.name = "EngineRequestError";
    this.code = code;
    this.diagnostics = diagnostics;
    this.sourceMap = sourceMap;
    this.backend = backend;
  }
}

export function createEngineClient() {
  let worker;
  let closed = false;
  let sequence = 0;
  const pending = new Map();

  function stop(error) {
    worker?.terminate();
    worker = undefined;
    for (const job of pending.values()) job.reject(error);
    pending.clear();
  }

  function getWorker() {
    if (worker) return worker;

    const instance = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
    instance.addEventListener("message", ({ data }) => {
      if (worker !== instance) return;
      if (data?.id === null && data.ok === false) {
        stop(new EngineRequestError(data.error));
        return;
      }
      const job = pending.get(data?.id);
      if (!job) return;
      pending.delete(data.id);
      if (data.ok === true) job.resolve(data.result);
      else if (data.ok === false) job.reject(new EngineRequestError(data.error));
      else job.reject(new EngineRequestError({ code: "workerProtocol", message: "Invalid engine worker response" }));
    });
    instance.addEventListener("error", (event) => {
      if (worker !== instance) return;
      event.preventDefault();
      stop(new EngineRequestError({
        code: "workerUnavailable",
        message: event.message || "The Latech engine worker could not run",
      }));
    });
    instance.addEventListener("messageerror", () => {
      if (worker !== instance) return;
      stop(new EngineRequestError({
        code: "workerProtocol",
        message: "Could not read the engine worker response",
      }));
    });
    worker = instance;
    return worker;
  }

  return {
    request(type, input) {
      return new Promise((resolve, reject) => {
        if (closed) {
          reject(new EngineRequestError({ code: "workerClosed", message: "The engine client has been closed" }));
          return;
        }
        const id = ++sequence;
        try {
          let message;
          if (type === "compile-source") {
            checkSourcePayload(input);
            message = { id, type, request: input };
          } else {
            message = { ...input, type, id };
          }
          const instance = getWorker();
          pending.set(id, { resolve, reject });
          instance.postMessage(message);
        } catch (error) {
          pending.delete(id);
          const workerCode = worker ? "workerProtocol" : "workerUnavailable";
          const code = error instanceof RequestError ? error.code : workerCode;
          reject(new EngineRequestError({ code, message: error.message }, { cause: error }));
        }
      });
    },
    dispose() {
      closed = true;
      stop(new EngineRequestError({ code: "workerClosed", message: "The engine client has been closed" }));
    },
  };
}
