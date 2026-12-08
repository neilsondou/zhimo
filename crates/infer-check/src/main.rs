use std::io::Write;
use std::time::Instant;

use anyhow::{Context, Result};
use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::{LlamaChatMessage, LlamaModel};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let manual = args.iter().any(|a| a == "--manual");
    let print_tmpl = args.iter().any(|a| a == "--tmpl");
    let nothink = args.iter().any(|a| a == "--nothink");
    let nothink_tag = args.iter().any(|a| a == "--nothink-tag");
    let sample = args.iter().any(|a| a == "--sample");
    let temperature: f32 = args
        .iter()
        .position(|a| a == "--temp")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(if manual { 0.72 } else { 0.6 });
    let system = args
        .iter()
        .position(|a| a == "--system")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let history_path = args
        .iter()
        .position(|a| a == "--history")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let max_gen: u32 = args
        .iter()
        .position(|a| a == "--max")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(512);
    let mut positional: Vec<String> = Vec::new();
    let mut it = args[1..].iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--manual" | "--tmpl" | "--nothink" | "--nothink-tag" | "--sample" => {}
            "--max" | "--system" | "--temp" | "--history" => {
                it.next();
            }
            _ => positional.push(a.clone()),
        }
    }
    if positional.is_empty() {
        eprintln!("用法: infer-check <model.gguf> [--manual] [--max N] [prompt]");
        std::process::exit(1);
    }
    let model_path = positional[0].clone();
    let user_prompt = positional
        .get(1)
        .map(|s| (*s).clone())
        .unwrap_or_else(|| "你好，请用一句话介绍你自己。".to_string());

    let backend = LlamaBackend::init().context("初始化 llama 后端失败")?;
    let model_params = LlamaModelParams::default().with_n_gpu_layers(99);
    let t0 = Instant::now();
    let model = LlamaModel::load_from_file(&backend, &model_path, &model_params)
        .with_context(|| format!("加载模型失败: {model_path}"))?;
    eprintln!("[probe] 模型加载耗时 {:?}", t0.elapsed());

    let prompt = if print_tmpl {
        let tmpl = model.chat_template(None).context("模型缺少 chat template")?;
        println!("{}", tmpl.to_str().context("模板不是 UTF-8")?);
        return Ok(());
    } else if manual {
        format!("<|im_start|>user\n{user_prompt}<|im_end|>\n<|im_start|>assistant\n")
    } else {
        let tmpl = model.chat_template(None).context("模型缺少 chat template")?;
        let content = if nothink_tag {
            format!("{user_prompt}\n/no_think")
        } else {
            user_prompt.clone()
        };
        let mut msgs = Vec::new();
        if let Some(system) = &system {
            msgs.push(LlamaChatMessage::new("system".into(), system.clone())?);
        }
        if let Some(path) = &history_path {
            let raw = std::fs::read_to_string(path).context("读取历史文件失败")?;
            let history: serde_json::Value = serde_json::from_str(&raw).context("历史文件不是有效 JSON")?;
            let turns = history.as_array().context("历史文件必须是数组")?;
            for turn in turns {
                let role = turn.get("role").and_then(|v| v.as_str()).context("历史缺少 role")?;
                let content = turn.get("content").and_then(|v| v.as_str()).context("历史缺少 content")?;
                msgs.push(LlamaChatMessage::new(role.into(), content.into())?);
            }
        }
        msgs.push(LlamaChatMessage::new("user".into(), content)?);
        let mut p = model
            .apply_chat_template(&tmpl, &msgs, true)
            .context("应用对话模板失败")?;
        if nothink {
            // 与模板 enable_thinking=false 完全一致：预填空 think 块
            p.push_str("<think>\n\n</think>\n\n");
        }
        p
    };

    let ctx_params = LlamaContextParams::default().with_n_ctx(std::num::NonZeroU32::new(4096));
    let mut ctx = model
        .new_context(&backend, ctx_params)
        .context("创建上下文失败")?;

    let vocab = model.vocab();
    let tokens = vocab.tokenize(prompt.as_bytes(), true, true);
    anyhow::ensure!(!tokens.is_empty() && tokens.len() < 4096, "prompt 分词异常");

    let mut batch = LlamaBatch::new(4096, 1);
    for (i, token) in tokens.iter().enumerate() {
        let last = i == tokens.len() - 1;
        batch.add(*token, i as i32, &[0], last)?;
    }
    let t1 = Instant::now();
    ctx.decode(&mut batch).context("prompt 解码失败")?;
    eprintln!("[probe] prompt {} tokens 处理耗时 {:?}", tokens.len(), t1.elapsed());

    let mut n_cur = tokens.len() as i32;
    let mut n_gen = 0u32;
    let max_gen = max_gen;
    let t2 = Instant::now();
    let mut out: Vec<u8> = Vec::new();
    let mut recent: Vec<i32> = Vec::new();
    let mut rng = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
        | 1;

    while n_gen < max_gen {
        let mut cands: Vec<(llama_cpp_2::token::LlamaToken, f32)> = ctx
            .candidates_ith(batch.n_tokens() - 1)
            .map(|c| {
                let id = c.id();
                let mut logit = c.logit();
                if recent.contains(&id.0) {
                    logit = if logit > 0.0 { logit / 1.25 } else { logit * 1.25 };
                }
                (id, logit)
            })
            .collect();
        cands.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let new_token = if sample {
            let temp = temperature;
            let top = cands[0].1;
            let probs: Vec<f32> = cands.iter().map(|(_, l)| ((l - top) / temp).exp()).collect();
            let sum: f32 = probs.iter().sum();
            let mut cutoff = sum * 0.92;
            let mut kept = Vec::new();
            for ((id, _), p) in cands.into_iter().zip(probs) {
                kept.push((id, p));
                cutoff -= p;
                if cutoff <= 0.0 {
                    break;
                }
            }
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let mut target = (rng as u32 as f32 / u32::MAX as f32) * kept.iter().map(|(_, p)| p).sum::<f32>();
            let mut chosen = kept.last().unwrap().0;
            for (id, p) in kept {
                target -= p;
                chosen = id;
                if target <= 0.0 {
                    break;
                }
            }
            chosen
        } else {
            cands[0].0
        };
        if recent.len() >= 64 {
            recent.remove(0);
        }
        recent.push(new_token.0);

        if vocab.is_eog(new_token) {
            break;
        }
        out.extend_from_slice(&vocab.token_to_piece(new_token, true, None));
        if String::from_utf8_lossy(&out).contains("<|im_end|>") {
            break;
        }

        batch.clear();
        batch.add(new_token, n_cur, &[0], true)?;
        n_cur += 1;
        n_gen += 1;
        ctx.decode(&mut batch).context("生成解码失败")?;
    }
    let mut text = String::from_utf8_lossy(&out).replace("<|im_end|>", "");
    if let Some(start) = text.find("<think>") {
        if let Some(end) = text[start..].find("</think>") {
            text.replace_range(start..start + end + "</think>".len(), "");
        }
    }
    println!("{}", text.trim());
    let secs = t2.elapsed().as_secs_f64();
    eprintln!(
        "[probe] 生成 {n_gen} tokens / {secs:.2}s = {:.1} t/s",
        n_gen as f64 / secs
    );
    Ok(())
}