//! Local sentence embeddings via bge-small-zh-v1.5 (GGUF, llama.cpp, CUDA).
//! Used by P7 semantic-memory vector retrieval (sqlite-vec).

use std::sync::OnceLock;

use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::LlamaModel;

pub(crate) const DIM: usize = 512;

struct Engine {
    backend: &'static LlamaBackend,
    model: &'static LlamaModel,
}

static ENGINE: OnceLock<Result<Engine, String>> = OnceLock::new();

fn engine() -> Result<&'static Engine, String> {
    ENGINE
        .get_or_init(|| {
            let path = crate::find_model("bge-small-zh-v1.5.gguf")
                .ok_or_else(|| "未找到 models/bge-small-zh-v1.5.gguf".to_string())?;
            let backend = crate::shared_backend()?;
            // bge-small is tiny; run on CPU to avoid competing with TTS/STT/tiny
            // for the 8GB VRAM (GPU embedding caused tiny context alloc failures).
            let params = LlamaModelParams::default().with_n_gpu_layers(0);
            let model = LlamaModel::load_from_file(backend, &path, &params)
                .map_err(|e| e.to_string())?;
            eprintln!("[embed] loaded bge-small-zh-v1.5 (dim={DIM})");
            Ok(Engine { backend, model: Box::leak(Box::new(model)) })
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub(crate) fn available() -> bool {
    crate::find_model("bge-small-zh-v1.5.gguf").is_some()
}

/// L2-normalized sentence embedding (512-d). Returns Err if model missing.
pub(crate) fn embed(text: &str) -> Result<Vec<f32>, String> {
    let eng = engine()?;
    let text = text.trim();
    if text.is_empty() {
        return Ok(vec![0.0; DIM]);
    }
    let ctx_params = LlamaContextParams::default()
        .with_embeddings(true)
        .with_n_ctx(std::num::NonZeroU32::new(512));
    let mut ctx = eng
        .model
        .new_context(eng.backend, ctx_params)
        .map_err(|e| e.to_string())?;
    let tokens = eng.model.vocab().tokenize(
        text.as_bytes().get(..text.len().min(2000)).unwrap_or(text.as_bytes()),
        true,
        true,
    );
    if tokens.is_empty() {
        return Ok(vec![0.0; DIM]);
    }
    let mut batch = LlamaBatch::new(512, 1);
    for (i, tok) in tokens.iter().take(512).enumerate() {
        let last = i == tokens.len().min(512) - 1;
        batch.add(*tok, i as i32, &[0], last).map_err(|e| e.to_string())?;
    }
    ctx.decode(&mut batch).map_err(|e| e.to_string())?;
    let emb = ctx.embeddings_seq_ith(0).map_err(|e| e.to_string())?;
    let mut out = emb.to_vec();
    out.resize(DIM, 0.0);
    let norm = out.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 1e-8 {
        for v in &mut out {
            *v /= norm;
        }
    }
    Ok(out)
}
