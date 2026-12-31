//! Host import implementations for WASM modules.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use wasmtime::{Engine, Extern, Linker, StoreLimits};

/// Key-value pair for WASM host storage iteration.
type WasmKvPair = (Vec<u8>, Vec<u8>);

/// Guest-to-host reads are capped at 1 MiB. Host-to-guest ABI buffers stay 4 KiB.
const MAX_HOST_READ_BYTES: usize = 1024 * 1024;
/// Log messages are capped separately so a guest cannot flood the host logger.
const MAX_HOST_LOG_BYTES: usize = 16 * 1024;
const MAX_OPEN_TREES: usize = 64;
const MAX_OPEN_ITERS: usize = 64;
const MAX_SCAN_PAIRS: usize = 100_000;
const MAX_SCAN_BYTES: usize = 8 * 1024 * 1024;

/// Minimal tree interface for WASM host storage. Embedder implements this.
pub trait WasmTree: Send + Sync {
    fn insert(&self, key: &[u8], value: &[u8]) -> Result<(), String>;
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, String>;
    fn remove(&self, key: &[u8]) -> Result<(), String>;

    /// Scan all key-value pairs for iteration. Used by host_storage_iter_*.
    fn scan(&self) -> Result<Vec<WasmKvPair>, String>;
}

/// Minimal storage interface. Embedder implements this (e.g. wraps blvm-node Database).
pub trait WasmStorage: Send + Sync {
    fn open_tree(&self, name: &str) -> Result<Arc<dyn WasmTree>, String>;
}

/// Active iterator: (pairs, current_index)
type IterState = (Vec<(Vec<u8>, Vec<u8>)>, usize);

/// Host context stored in the wasmtime Store.
pub struct WasmHostContext {
    storage: Arc<dyn WasmStorage>,
    config: HashMap<String, String>,
    trees: RefCell<HashMap<i32, Arc<dyn WasmTree>>>,
    next_tree_id: RefCell<i32>,
    iters: RefCell<HashMap<i32, IterState>>,
    next_iter_id: RefCell<i32>,
    /// [`StoreLimits`] wired via [`wasmtime::Store::limiter`] for memory/instance caps.
    pub(crate) wasm_limits: StoreLimits,
    /// Fuel reset before each guest entry when [`wasmtime::Config::consume_fuel`] is enabled.
    pub(crate) fuel_per_invocation: u64,
    /// `host_node_call`. Set by the node after the module's permissions are registered.
    pub(crate) node_call: Option<blvm_node::module::wasm::WasmHostNodeCall>,
}

impl WasmHostContext {
    pub fn new(storage: Arc<dyn WasmStorage>, config: HashMap<String, String>) -> Self {
        let wasm_limits = crate::module::wasm::limits::store_limits(&config);
        let fuel_per_invocation = crate::module::wasm::limits::fuel_per_invocation(&config);
        Self {
            storage,
            config,
            trees: RefCell::new(HashMap::new()),
            next_tree_id: RefCell::new(1),
            iters: RefCell::new(HashMap::new()),
            next_iter_id: RefCell::new(1),
            wasm_limits,
            fuel_per_invocation,
            node_call: None,
        }
    }

    fn open_tree(&self, name: &str) -> Result<i32, String> {
        if self.trees.borrow().len() >= MAX_OPEN_TREES {
            return Err(format!("open tree limit is {MAX_OPEN_TREES}"));
        }
        let tree = self.storage.open_tree(name)?;
        let id = {
            let mut next = self.next_tree_id.borrow_mut();
            let id = *next;
            *next += 1;
            id
        };
        self.trees.borrow_mut().insert(id, tree);
        Ok(id)
    }

    fn get_tree(&self, tree_id: i32) -> Result<Arc<dyn WasmTree>, String> {
        self.trees
            .borrow()
            .get(&tree_id)
            .cloned()
            .ok_or_else(|| format!("Unknown tree_id {tree_id}"))
    }

    fn iter_open(&self, tree_id: i32) -> Result<i32, String> {
        if self.iters.borrow().len() >= MAX_OPEN_ITERS {
            return Err(format!("open iterator limit is {MAX_OPEN_ITERS}"));
        }
        let tree = self.get_tree(tree_id)?;
        let pairs = tree.scan()?;
        if pairs.len() > MAX_SCAN_PAIRS {
            return Err(format!("scan exceeds {MAX_SCAN_PAIRS} pairs"));
        }
        let total_bytes: usize = pairs.iter().map(|(k, v)| k.len() + v.len()).sum();
        if total_bytes > MAX_SCAN_BYTES {
            return Err(format!("scan exceeds {MAX_SCAN_BYTES} bytes"));
        }
        let id = {
            let mut next = self.next_iter_id.borrow_mut();
            let id = *next;
            *next += 1;
            id
        };
        self.iters.borrow_mut().insert(id, (pairs, 0));
        Ok(id)
    }

    fn iter_peek(&self, iter_handle: i32) -> Result<Option<WasmKvPair>, String> {
        let iters = self.iters.borrow();
        let (pairs, idx) = iters
            .get(&iter_handle)
            .ok_or_else(|| format!("Unknown iter_handle {iter_handle}"))?;
        if *idx >= pairs.len() {
            return Ok(None);
        }
        Ok(Some(pairs[*idx].clone()))
    }

    fn iter_advance(&self, iter_handle: i32) -> Result<(), String> {
        let mut iters = self.iters.borrow_mut();
        let (pairs, idx) = iters
            .get_mut(&iter_handle)
            .ok_or_else(|| format!("Unknown iter_handle {iter_handle}"))?;
        if *idx < pairs.len() {
            *idx += 1;
        }
        Ok(())
    }

    fn iter_close(&self, iter_handle: i32) {
        self.iters.borrow_mut().remove(&iter_handle);
    }
}

pub fn create_host_imports(engine: &Engine) -> Result<Linker<WasmHostContext>, String> {
    let mut linker = Linker::new(engine);

    linker
        .func_wrap(
            "env",
            "host_log",
            |mut caller: wasmtime::Caller<'_, WasmHostContext>, level: i32, ptr: i32, len: i32| {
                if len <= 0 {
                    return;
                }
                let Some(buf) = read_slice_capped(&mut caller, ptr, len, MAX_HOST_LOG_BYTES) else {
                    return;
                };
                let msg = String::from_utf8_lossy(&buf);
                match level {
                    0 => tracing::trace!("[wasm] {}", msg),
                    1 => tracing::debug!("[wasm] {}", msg),
                    2 => tracing::info!("[wasm] {}", msg),
                    3 => tracing::warn!("[wasm] {}", msg),
                    _ => tracing::error!("[wasm] {}", msg),
                }
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "env",
            "host_storage_open_tree",
            |mut caller: wasmtime::Caller<'_, WasmHostContext>,
             name_ptr: i32,
             name_len: i32|
             -> i32 {
                read_str_and_then(&mut caller, name_ptr, name_len, |ctx, name| {
                    ctx.open_tree(name).map_err(|e| e.to_string())
                })
                .unwrap_or(-1)
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "env",
            "host_storage_put",
            |mut caller: wasmtime::Caller<'_, WasmHostContext>,
             tree_id: i32,
             k_ptr: i32,
             k_len: i32,
             v_ptr: i32,
             v_len: i32|
             -> i32 {
                let Some(k) = read_slice(&mut caller, k_ptr, k_len) else {
                    return -1;
                };
                let Some(v) = read_slice(&mut caller, v_ptr, v_len) else {
                    return -1;
                };
                let ctx = caller.data();
                let tree = match ctx.get_tree(tree_id) {
                    Ok(t) => t,
                    Err(_) => return -1,
                };
                tree.insert(&k, &v).map(|_| 0).unwrap_or(-1)
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "env",
            "host_storage_get",
            |mut caller: wasmtime::Caller<'_, WasmHostContext>,
             tree_id: i32,
             k_ptr: i32,
             k_len: i32,
             out_ptr: i32,
             out_len: i32|
             -> i32 {
                if out_len < 0 {
                    return -1;
                }
                let Some(k) = read_slice(&mut caller, k_ptr, k_len) else {
                    return -1;
                };
                let ctx = caller.data();
                let tree = match ctx.get_tree(tree_id) {
                    Ok(t) => t,
                    Err(_) => return -1,
                };
                let value = match tree.get(&k) {
                    Ok(Some(v)) => v,
                    Ok(None) | Err(_) => return -1,
                };
                if (out_len as u32 as usize) < value.len() {
                    return -1;
                }
                write_slice(&mut caller, out_ptr, out_len, &value)
                    .map(|_| value.len() as i32)
                    .unwrap_or(-1)
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "env",
            "host_storage_remove",
            |mut caller: wasmtime::Caller<'_, WasmHostContext>,
             tree_id: i32,
             k_ptr: i32,
             k_len: i32|
             -> i32 {
                let Some(k) = read_slice(&mut caller, k_ptr, k_len) else {
                    return -1;
                };
                let ctx = caller.data();
                let tree = match ctx.get_tree(tree_id) {
                    Ok(t) => t,
                    Err(_) => return -1,
                };
                tree.remove(&k).map(|_| 0).unwrap_or(-1)
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "env",
            "host_storage_iter_open",
            |caller: wasmtime::Caller<'_, WasmHostContext>, tree_id: i32| -> i32 {
                caller.data().iter_open(tree_id).unwrap_or(-1)
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "env",
            "host_storage_iter_next",
            |mut caller: wasmtime::Caller<'_, WasmHostContext>,
             iter_handle: i32,
             k_out_ptr: i32,
             k_out_len: i32,
             v_out_ptr: i32,
             v_out_len: i32|
             -> i32 {
                if k_out_len < 0 || v_out_len < 0 {
                    return -1;
                }
                let (k, v) = match caller.data().iter_peek(iter_handle) {
                    Ok(Some(pair)) => pair,
                    Ok(None) => return 0,
                    Err(_) => return -1,
                };
                if (k_out_len as u32 as usize) < k.len() || (v_out_len as u32 as usize) < v.len() {
                    return -1;
                }
                if write_slice(&mut caller, k_out_ptr, k_out_len, &k).is_err() {
                    return -1;
                }
                if write_slice(&mut caller, v_out_ptr, v_out_len, &v).is_err() {
                    return -1;
                }
                if caller.data().iter_advance(iter_handle).is_err() {
                    return -1;
                }
                1
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "env",
            "host_storage_iter_close",
            |caller: wasmtime::Caller<'_, WasmHostContext>, iter_handle: i32| {
                caller.data().iter_close(iter_handle);
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "env",
            "host_config_get",
            |mut caller: wasmtime::Caller<'_, WasmHostContext>,
             key_ptr: i32,
             key_len: i32,
             out_ptr: i32,
             out_len: i32|
             -> i32 {
                if out_len < 0 {
                    return -1;
                }
                let Some(key) = read_str(&mut caller, key_ptr, key_len) else {
                    return -1;
                };
                let ctx = caller.data();
                let value = ctx.config.get(&key).cloned().unwrap_or_default();
                let bytes = value.as_bytes();
                if (out_len as u32 as usize) < bytes.len() {
                    return -1;
                }
                write_slice(&mut caller, out_ptr, out_len, bytes)
                    .map(|_| bytes.len() as i32)
                    .unwrap_or(-1)
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "env",
            "host_ctx_storage_open_tree",
            |mut caller: wasmtime::Caller<'_, WasmHostContext>,
             _ctx_handle: i32,
             name_ptr: i32,
             name_len: i32|
             -> i32 {
                read_str_and_then(&mut caller, name_ptr, name_len, |ctx, name| {
                    ctx.open_tree(name).map_err(|e| e.to_string())
                })
                .unwrap_or(-1)
            },
        )
        .map_err(|e| e.to_string())?;

    linker
        .func_wrap(
            "env",
            "host_node_call",
            |mut caller: wasmtime::Caller<'_, WasmHostContext>,
             method_ptr: i32,
             method_len: i32,
             args_ptr: i32,
             args_len: i32|
             -> (i32, i32) {
                const OUT_OFFSET: usize = 0x3000;
                const OUT_MAX: usize = 0x1000;
                let Some(method) = read_str(&mut caller, method_ptr, method_len) else {
                    return (0, 0);
                };
                let Some(args) = read_str(&mut caller, args_ptr, args_len) else {
                    return (0, 0);
                };
                let call = caller.data().node_call.clone();
                let body = match call {
                    Some(call) => call(&method, &args),
                    None => Err("host_node_call is not configured".to_string()),
                };
                let json = match body {
                    Ok(json) => json,
                    Err(err) => serde_json::json!({ "error": err }).to_string(),
                };
                let bytes = json.into_bytes();
                if bytes.len() > OUT_MAX {
                    return (0, 0);
                }
                let Some(mem) = caller.get_export("memory").and_then(Extern::into_memory) else {
                    return (0, 0);
                };
                if mem.write(&mut caller, OUT_OFFSET, &bytes).is_err() {
                    return (0, 0);
                }
                (OUT_OFFSET as i32, bytes.len() as i32)
            },
        )
        .map_err(|e| e.to_string())?;

    Ok(linker)
}

fn read_str_and_then<F, R>(
    caller: &mut wasmtime::Caller<'_, WasmHostContext>,
    ptr: i32,
    len: i32,
    f: F,
) -> Result<R, String>
where
    F: FnOnce(&WasmHostContext, &str) -> Result<R, String>,
{
    let s = read_str(caller, ptr, len).ok_or_else(|| "read_str failed".to_string())?;
    f(caller.data(), &s)
}

fn read_str(
    caller: &mut wasmtime::Caller<'_, WasmHostContext>,
    ptr: i32,
    len: i32,
) -> Option<String> {
    let bytes = read_slice(caller, ptr, len)?;
    String::from_utf8(bytes).ok()
}

fn guest_range(ptr: i32, len: i32, mem_len: usize, cap: usize) -> Option<(usize, usize)> {
    if len < 0 {
        return None;
    }
    if len == 0 {
        return Some((0, 0));
    }
    let len_u = len as u32 as usize;
    if len_u > cap {
        return None;
    }
    let start = ptr as u32 as usize;
    let end = start.checked_add(len_u)?;
    if end > mem_len {
        return None;
    }
    Some((start, end))
}

fn read_slice(
    caller: &mut wasmtime::Caller<'_, WasmHostContext>,
    ptr: i32,
    len: i32,
) -> Option<Vec<u8>> {
    read_slice_capped(caller, ptr, len, MAX_HOST_READ_BYTES)
}

fn read_slice_capped(
    caller: &mut wasmtime::Caller<'_, WasmHostContext>,
    ptr: i32,
    len: i32,
    cap: usize,
) -> Option<Vec<u8>> {
    if len < 0 {
        return None;
    }
    if len == 0 {
        return Some(vec![]);
    }
    let mem = caller.get_export("memory")?.into_memory()?;
    let mem_len = mem.data_size(&caller);
    let (start, end) = guest_range(ptr, len, mem_len, cap)?;
    let mut buf = vec![0u8; end - start];
    mem.read(caller, start, &mut buf).ok()?;
    Some(buf)
}

fn write_slice(
    caller: &mut wasmtime::Caller<'_, WasmHostContext>,
    ptr: i32,
    max_len: i32,
    data: &[u8],
) -> Result<(), String> {
    if max_len < 0 {
        return Err("negative output length".to_string());
    }
    let max = max_len as u32 as usize;
    let to_write = data.len().min(max);
    if to_write == 0 && !data.is_empty() {
        return Err("output buffer too small".to_string());
    }
    if to_write == 0 {
        return Ok(());
    }
    let mem = caller
        .get_export("memory")
        .and_then(Extern::into_memory)
        .ok_or_else(|| "no memory export".to_string())?;
    let mem_len = mem.data_size(&caller);
    let start = ptr as u32 as usize;
    let end = start
        .checked_add(to_write)
        .ok_or_else(|| "output range overflow".to_string())?;
    if end > mem_len {
        return Err("output range outside memory".to_string());
    }
    mem.write(caller, start, &data[..to_write])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_range_rejects_negative_and_overflow() {
        assert!(guest_range(0, -1, 64, 32).is_none());
        assert!(guest_range(60, 8, 64, 32).is_none());
        assert!(guest_range(0, 33, 64, 32).is_none());
        assert_eq!(guest_range(4, 8, 64, 32), Some((4, 12)));
        assert_eq!(guest_range(0, 0, 64, 32), Some((0, 0)));
    }
}
