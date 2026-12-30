import {
  createOnMessage as __wasmCreateOnMessageForFsProxy,
  getDefaultContext as __emnapiGetDefaultContext,
  instantiateNapiModule as __emnapiInstantiateNapiModule,
  WASI as __WASI,
} from '@napi-rs/wasm-runtime'
import { memfs } from '@napi-rs/wasm-runtime/fs'


export const { fs: __fs, vol: __volume } = memfs()

const __wasi = new __WASI({
  version: 'preview1',
  fs: __fs,
  preopens: {
    '/': '/',
  },
})

const __wasmUrl = import.meta.env?.BASE_URL
  ? `${import.meta.env.BASE_URL}celox.wasm32-wasi.wasm`
  : '/celox.wasm32-wasi.wasm'
const __emnapiContext = __emnapiGetDefaultContext()


const __sharedMemory = new WebAssembly.Memory({
  initial: 4000,
  maximum: 65536,
  shared: typeof SharedArrayBuffer !== 'undefined',
})

const {
  instance: __napiInstance,
  module: __wasiModule,
  napiModule: __napiModule,
} = await __emnapiInstantiateNapiModule(__wasmUrl, {
  context: __emnapiContext,
  // Only the compiler worker uses asynchronous jobs. The UI heap is synchronous.
  asyncWorkPoolSize: typeof WorkerGlobalScope !== 'undefined' && typeof SharedArrayBuffer !== 'undefined' ? 4 : 0,
  wasi: __wasi,
  onCreateWorker() {
    const worker = new Worker(new URL('./wasi-worker-browser.mjs', import.meta.url).href, {
      type: 'module',
    })
    worker.addEventListener('message', __wasmCreateOnMessageForFsProxy(__fs))

    return worker
  },
  overwriteImports(importObject) {
    importObject.env = {
      ...importObject.env,
      ...importObject.napi,
      ...importObject.emnapi,
      memory: __sharedMemory,
    }
    return importObject
  },
  beforeInit({ instance }) {
    for (const name of Object.keys(instance.exports)) {
      if (name.startsWith('__napi_register__')) {
        instance.exports[name]()
      }
    }
  },
})
export default __napiModule.exports
export const NativeSimulatorHandle = __napiModule.exports.NativeSimulatorHandle
export const clearJitCache = __napiModule.exports.clearJitCache
export const genTs = __napiModule.exports.genTs
export const genTsFromSource = __napiModule.exports.genTsFromSource
export const runTimedTestbench = __napiModule.exports.runTimedTestbench
export const WasmRuntimeHeap = __napiModule.exports.WasmRuntimeHeap
