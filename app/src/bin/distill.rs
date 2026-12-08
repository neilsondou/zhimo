use std::io::{BufRead, Write};
use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::{LlamaChatMessage, LlamaModel};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 { eprintln!("usage: distill model.gguf input.jsonl output.jsonl"); return; }
    let backend = LlamaBackend::init().unwrap();
    let model = LlamaModel::load_from_file(&backend, &args[1], &LlamaModelParams::default().with_n_gpu_layers(99)).unwrap();
    let tmpl = model.chat_template(None).unwrap();
    let input = std::fs::File::open(&args[2]).unwrap();
    let mut output = std::fs::File::create(&args[3]).unwrap();
    let vocab = model.vocab();
    let threads = std::thread::available_parallelism().map(|n| (n.get() as i32).min(12)).unwrap_or(8);
    let system = "你叫知默，是一个人工智能助手。请用自然、清楚、朴素的简体中文回答，像正常对话，不像客服。不要文艺，不要诗意，不要省略号，不要自称大型语言模型，不要提 Qwen 或其他底座模型。闲聊一般一到三句；复杂问题可以分点。不知道就直说。";
    for (idx, line) in std::io::BufReader::new(input).lines().enumerate() {
        let line = line.unwrap();
        if line.trim().is_empty() { continue; }
        let prompt: String = serde_json::from_str(&line).unwrap();
        let msgs = vec![
            LlamaChatMessage::new("system".into(), system.into()).unwrap(),
            LlamaChatMessage::new("user".into(), prompt.clone()).unwrap(),
        ];
        let mut full = model.apply_chat_template(&tmpl, &msgs, true).unwrap();
        full.push_str("<think>\n\n</think>\n\n");
        let ctxp = LlamaContextParams::default().with_n_ctx(std::num::NonZeroU32::new(2048)).with_n_threads(threads).with_n_threads_batch(threads);
        let mut ctx = model.new_context(&backend, ctxp).unwrap();
        let tokens = vocab.tokenize(full.as_bytes(), true, true);
        let mut batch = LlamaBatch::new(2048, 1);
        for (i, tok) in tokens.iter().enumerate() { batch.add(*tok, i as i32, &[0], i == tokens.len()-1).unwrap(); }
        ctx.decode(&mut batch).unwrap();
        let mut out: Vec<u8> = Vec::new();
        let mut cur = tokens.len() as i32;
        let max_gen: usize = std::env::var("DISTILL_MAX").ok().and_then(|v| v.parse().ok()).unwrap_or(192);
        for _ in 0..max_gen {
            let next = ctx.candidates_ith(batch.n_tokens()-1).max_by(|a,b| a.logit().partial_cmp(&b.logit()).unwrap()).unwrap().id();
            if vocab.is_eog(next) { break; }
            out.extend_from_slice(&vocab.token_to_piece(next, true, None));
            let s = String::from_utf8_lossy(&out);
            if s.contains("<|im_end|>") { break; }
            if s.len() > 1200 { break; }
            batch.clear(); batch.add(next, cur, &[0], true).unwrap(); cur += 1;
            ctx.decode(&mut batch).unwrap();
        }
        let text = String::from_utf8_lossy(&out).replace("<|im_end|>", "").replace("<think>", "").replace("</think>", "").trim().to_string();
        let row = serde_json::json!({"conversations":[{"role":"user","content":prompt},{"role":"assistant","content":text}]});
        writeln!(output, "{}", row).unwrap();
        output.flush().unwrap();
        if idx % 10 == 0 { eprintln!("[distill] {idx}"); }
    }
}
