const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

function fmtReset(ts) {
  if (!ts) return "—";
  const now = Date.now() / 1000;
  const diff = ts - now;
  if (diff <= 0) return "now";
  const mins = Math.round(diff / 60);
  if (mins < 60) return `in ${mins}m`;
  const hours = Math.floor(mins / 60);
  const remMin = mins % 60;
  if (hours < 24) return `in ${hours}h ${remMin}m`;
  const days = Math.floor(hours / 24);
  const remH = hours % 24;
  return `in ${days}d ${remH}h`;
}

function fillClass(pct) {
  if (pct >= 90) return "fill crit";
  if (pct >= 70) return "fill warn";
  return "fill";
}

function renderWindow(prefix, w) {
  const pctEl = document.getElementById(`${prefix}-pct`);
  const fillEl = document.getElementById(`${prefix}-fill`);
  const resetEl = document.getElementById(`${prefix}-reset`);
  if (!w) {
    pctEl.textContent = "—";
    fillEl.style.width = "0%";
    fillEl.className = "fill";
    resetEl.textContent = "—";
    return;
  }
  pctEl.textContent = `${w.used_percent.toFixed(0)}%`;
  fillEl.style.width = `${Math.min(100, w.used_percent)}%`;
  fillEl.className = fillClass(w.used_percent);
  resetEl.textContent = fmtReset(w.resets_at);
}

function renderProvider(key, usage) {
  const srcEl = document.getElementById(`${key}-src`);
  const planEl = document.getElementById(`${key}-plan`);
  if (planEl) planEl.textContent = usage?.plan ? `· ${usage.plan}` : "";
  if (!usage) {
    srcEl.textContent = "no data";
    renderWindow(`${key}-short`, null);
    renderWindow(`${key}-long`, null);
    return;
  }
  srcEl.textContent = usage.source ?? "";
  renderWindow(`${key}-short`, usage.short);
  renderWindow(`${key}-long`, usage.long);
}

function renderSnapshot(snap) {
  renderProvider("claude", snap?.claude);
  renderProvider("codex", snap?.codex);
}

async function init() {
  try {
    renderSnapshot(await invoke("get_snapshot"));
  } catch (err) {
    console.error("get_snapshot failed", err);
  }
  await listen("snapshot", (e) => renderSnapshot(e.payload));
  setInterval(async () => {
    try {
      renderSnapshot(await invoke("get_snapshot"));
    } catch {
      /* ignore */
    }
  }, 30_000);
}

init();
