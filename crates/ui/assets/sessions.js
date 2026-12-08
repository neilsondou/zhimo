(function () {
  "use strict";
  const KEY = "zhimo.sessions.v1";
  const ACTIVE = "zhimo.activeSession.v1";

  function readLocal() {
    try {
      const v = JSON.parse(localStorage.getItem(KEY) || "[]");
      return Array.isArray(v) ? v : [];
    } catch (e) {
      return [];
    }
  }
  function writeLocal(rows) {
    localStorage.setItem(KEY, JSON.stringify(rows));
  }
  function invoke(name, args) {
    return window.__TAURI__.core.invoke(name, args || {});
  }
  function toStored(messages) {
    return (messages || []).map((m) => ({
      role: m.user ? "user" : "assistant",
      content: m.text,
      bc: !!m.bc,
      think: m.think || null,
    }));
  }
  function toUi(messages) {
    return (messages || []).map((m) => ({
      text: m.content,
      user: m.role === "user",
      bc: !!m.bc,
      think: m.think || null,
    }));
  }
  function makeLocal() {
    const now = Date.now();
    return {
      id: "local-" + now.toString(16) + "-" + Math.random().toString(16).slice(2, 8),
      title: "新对话",
      summary: "新对话",
      archived: false,
      created_at: now,
      updated_at: now,
      messages: [],
    };
  }

  async function list() {
    if (window.__TAURI__) {
      return JSON.stringify(await invoke("list_sessions"));
    }
    return JSON.stringify(readLocal().filter((s) => !s.archived).sort((a, b) => a.created_at - b.created_at).map(({ messages, ...s }) => ({ ...s, has_messages: !!(messages && messages.length) })));
  }

  async function create() {
    if (window.__TAURI__) {
      return JSON.stringify(await invoke("create_session", {}));
    }
    const rows = readLocal();
    const s = makeLocal();
    rows.unshift(s);
    writeLocal(rows);
    return JSON.stringify({ id: s.id, title: s.title, summary: s.summary, created_at: s.created_at, updated_at: s.updated_at, has_messages: false });
  }

  async function load(id) {
    if (window.__TAURI__) {
      const stored = await invoke("load_session", { id });
      return JSON.stringify(toUi(stored));
    }
    const s = readLocal().find((x) => x.id === id);
    return JSON.stringify(s ? toUi(s.messages) : []);
  }

  async function preview(id) {
    if (window.__TAURI__) {
      return JSON.stringify(await invoke("preview_session", { id }));
    }
    const s = readLocal().find((x) => x.id === id);
    return JSON.stringify(s ? toUi((s.messages || []).slice(-6)) : []);
  }

  async function save(id, messages) {
    if (typeof messages === "string") {
      try { messages = JSON.parse(messages); } catch (e) { messages = []; }
    }
    if (window.__TAURI__) {
      return JSON.stringify(await invoke("save_session", { id, messages: toStored(messages) }));
    }
    const rows = readLocal();
    let s = rows.find((x) => x.id === id);
    let fresh = false;
    if (!s) {
      s = makeLocal();
      s.id = id;
      rows.unshift(s);
      fresh = true;
    }
    const stored = toStored(messages);
    if (!fresh && JSON.stringify(s.messages) === JSON.stringify(stored)) {
      const { messages: _messages, ...info } = s;
      return JSON.stringify({ ...info, has_messages: stored.length > 0 });
    }
    s.messages = stored;
    const first = s.messages.find((m) => m.role === "user");
    s.title = first && first.content.trim() ? first.content.trim().slice(0, 28) : "新对话";
    s.summary = first && first.content.trim() ? first.content.trim().slice(0, 120) : "新对话";
    s.archived = false;
    s.updated_at = Date.now();
    rows.sort((a, b) => a.created_at - b.created_at);
    writeLocal(rows);
    return JSON.stringify({ id: s.id, title: s.title, summary: s.summary, created_at: s.created_at, updated_at: s.updated_at, has_messages: stored.length > 0 });
  }

  async function remove(id) {
    if (window.__TAURI__) {
      await invoke("delete_session", { id });
      return;
    }
    writeLocal(readLocal().filter((x) => x.id !== id));
  }

  async function archive(id) {
    if (window.__TAURI__) {
      await invoke("archive_session", { id });
      return;
    }
    const rows = readLocal();
    const s = rows.find((x) => x.id === id);
    if (s) s.archived = true;
    writeLocal(rows);
  }

  async function clear(id) {
    if (window.__TAURI__) {
      await invoke("clear_session", { id });
      return;
    }
    const rows = readLocal();
    const s = rows.find((x) => x.id === id);
    if (s) {
      s.messages = [];
      s.summary = "";
      s.updated_at = Date.now();
    }
    writeLocal(rows);
  }

  window.__zhimoSessionApi = {
    list,
    create,
    load,
    preview,
    save,
    remove,
    archive,
    clear,
    getActive: () => localStorage.getItem(ACTIVE) || "",
    setActive: (id) => localStorage.setItem(ACTIVE, id || ""),
  };
})();
