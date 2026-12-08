<img src="assets/banner.svg" width="100%" alt="知默 Zhimo — a local-first AI client for zhimo-tiny">

# 知默 / Zhimo

**一个通用、本地优先的 AI 客户端，为 `zhimo-tiny` 设计。**  
**A general-purpose, local-first AI client designed for `zhimo-tiny`.**

网站 / Website: <https://zhimo.dou.asia>  
仓库 / Repository: <https://github.com/neilsondou/zhimo>

---

## 01 / 定位

知默不是网页聊天壳，而是一套完整的本地 AI 客户端：桌面界面、模型推理、语音输入输出、记忆、工具调用与会话存储都在同一个进程里完成。

它面向 `zhimo-tiny` 这类小参数量本地模型设计，重点不是参数规模，而是把 **响应速度、语音体验、数据边界和可维护性** 做好。对话默认只由本地 GGUF 模型生成；可选的在线模型只作为后台顾问提供建议，不直接面对用户。

## 02 / 功能

- **本地对话**：llama.cpp + CUDA，支持在 `models/` 中自动发现并切换其他 GGUF 基础模型；只做文件头与类型检查，不强制试跑。
- **语音链路**：本地唤醒、流式 TTS、Whisper 语音识别、语义打断与自回声抑制。
- **会话与记忆**：SQLite 持久化会话、消息、语义记忆、关系阶段与用户偏好；会话删除、清空、悬浮预览。
- **工具与 Agent**：Skills / MCP、本地时间与系统信息、待办、日程、天气/搜索（可选联网）、只读文件查询。
- **本地控制**：白名单目录内的文件读取、写入与系统打开；写入和打开需要逐次确认。
- **桌面体验**：单实例启动、启动页、主题切换、中/英/日界面、本地字体、启动日志目录。
- **隐私边界**：会话、语音、记忆与模型全部保存在本机；默认不上传任何内容。

## 03 / 架构

```text
Dioxus 0.6 UI (WASM)
        │  Tauri commands / events
        ▼
Rust host (zhimo-app)
        ├── llama.cpp (CUDA) ──► zhimo-tiny / other GGUF
        ├── MOSS-TTS-Nano + ONNX Runtime (CUDA)
        ├── Whisper Small (CUDA)
        ├── SQLite ──► sessions / memory / prefs
        └── Skills · MCP · local tools · alarms
```

几个关键约束：

1. 全进程只初始化一个 `LlamaBackend`，对话模型与嵌入模型共用，避免 CUDA 上下文冲突。
2. LLM token 流按完整 UTF-8 字符边界处理，再按标点切句送入 TTS；首句优先合成与播放。
3. 音频输出使用无锁环形缓冲，实时回调不取锁；重采样跨块保持相位。
4. 语音打断以“识别到有意义的句子”为准，环境噪声不会打断播放；打断后不补播剩余句子。
5. 会话保存采用防抖与增量比较；删除后的延迟保存不会把会话重新写回。

## 04 / 目录

| 路径 | 内容 |
|---|---|
| `app/` | Tauri 2 主机进程：推理、SQLite、语音状态机、TTS/STT、工具与命令 |
| `crates/ui/` | Dioxus 0.6 前端（WASM），三列界面、Orb、工作台 |
| `crates/infer-check/` | 独立 GGUF 推理探针 |
| `third_party/moss-tts-nano/` | vendored MOSS-TTS-Nano Rust 实现 |
| `tools/gguf-convert/` | HF → GGUF 转换工具 |
| `scripts/` | 构建、运行库部署与提示音脚本 |
| `assets/banner.svg` | README 横幅 |
| `docs/` | 静态宣传页（GitHub Pages） |
| `models/` | 模型与运行库，手动放置，不入库 |
| `samples/` | 用户音色样本，不入库 |

## 05 / 运行

环境：Windows 10/11、NVIDIA GPU、Rust 1.100、Dioxus CLI、CMake/Ninja、LLVM/Clang。

模型与运行库不随仓库分发，需要手动放入 `models/`：

```text
models/
├── zhimo-tiny.gguf
├── MOSS-TTS-Nano-100M-ONNX/
├── MOSS-Audio-Tokenizer-Nano-ONNX/
├── whisper-small/ggml-small.bin
├── onnxruntime.dll
├── onnxruntime_providers_cuda.dll
├── cudnn*_9.dll
└── sounds/
```

构建：

```bat
cd crates/ui
dx build --release

cd ../..
scripts\build-release.bat
```

产物：`target/cuda-release/release/zhimo-app.exe`。根目录的 `启动知默.bat` 指向该文件。

自测：

```bat
zhimo-app.exe --quality-smoke   :: 对话、事实与边界
zhimo-app.exe --data-smoke      :: 会话、待办、日程、声纹、文件控制、模型扫描
zhimo-app.exe --voice-lab       :: 无麦克风的 TTS → 模糊化 → Whisper → 打断测试链
```

## 06 / 网站

宣传页在 `docs/`，通过 GitHub Pages 发布，自定义域名为 `zhimo.dou.asia`。

页面只保留一个 GitHub 链接，不引入外部字体、脚本或图片，移动端与桌面端共用同一套灰阶样式。

## 07 / 说明

- 训练工程与训练数据不在本仓库；本仓库只包含客户端与运行时集成。
- `models/`、`samples/`、构建产物和内部文档不会进入版本库。
- 在线顾问是可选能力，需要在「工作台」配置 API；关闭后客户端保持纯本地运行。
