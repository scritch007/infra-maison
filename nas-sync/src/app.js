"use strict";
let current = "";
let loading = false;
let running = false;
let submitting = false;
let statusKnown = false;
const element = id => document.getElementById(id);

async function api(url, options) {
  const response = await fetch(url, options);
  if (!response.ok) {
    const text = await response.text();
    let message = text;
    try { message = JSON.parse(text).error || text; } catch { /* Non-JSON HTTP error. */ }
    throw new Error(message || `HTTP ${response.status}`);
  }
  return response.status === 202 ? null : response.json();
}

function buttons() {
  element("copy").disabled = !current || loading || running || submitting || !statusKnown;
  element("up").disabled = !current || loading;
  document.querySelectorAll("#folders button").forEach(button => { button.disabled = loading; });
}

async function browse(path) {
  loading = true;
  buttons();
  element("error").textContent = "";
  try {
    const listing = await api(`/api/folders?path=${encodeURIComponent(path)}`);
    current = listing.path;
    element("path").textContent = `/${current}`;
    element("folders").replaceChildren();
    for (const name of listing.folders) {
      const item = document.createElement("li");
      const button = document.createElement("button");
      button.textContent = name;
      button.addEventListener("click", () => browse(current ? `${current}/${name}` : name));
      item.append(button);
      element("folders").append(item);
    }
    if (!listing.folders.length) {
      const item = document.createElement("li");
      item.textContent = "No subfolders. You can copy the current folder.";
      element("folders").append(item);
    }
  } catch (error) {
    element("error").textContent = error.message;
  } finally {
    loading = false;
    buttons();
  }
}

function size(bytes) {
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) { value /= 1024; unit += 1; }
  return `${value.toFixed(unit ? 1 : 0)} ${units[unit]}`;
}

function duration(seconds) {
  const s = Math.floor(seconds);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  return h ? `${h}h ${m}m` : m ? `${m}m ${s % 60}s` : `${s}s`;
}

function fillList(id, items) {
  element(id).replaceChildren(...items.map(text => {
    const item = document.createElement("li");
    item.textContent = text;
    return item;
  }));
}

// File counts are used rather than bytes: AllDebrid reports some file sizes as 0.
function showProgress(job) {
  const progress = job?.progress;
  element("progress").hidden = !progress;
  if (!progress) return;
  const total = progress.totalTransfers;
  const bar = element("bar");
  if (total) { bar.max = total; bar.value = progress.transfers; } else if (job.status === "running") { bar.removeAttribute("value"); } else { bar.max = 1; bar.value = 1; }
  const counted = job.status === "running" ? " (total grows while folders are listed)" : "";
  element("files").textContent = `Files copied: ${progress.transfers} / ${total}${counted}`
    + ` · already present, skipped: ${progress.checks}`
    + (progress.errors ? ` · errors: ${progress.errors}` : "");
  const speed = job.status === "running" && progress.speed ? ` at ${size(progress.speed)}/s average` : "";
  element("data").textContent = `Data copied: ${size(progress.bytes)}${speed} · elapsed ${duration(progress.elapsedTime)}`;
  element("active").hidden = !progress.transferring.length;
  fillList("transferring", progress.transferring.map(file =>
    file.size ? `${file.name} — ${size(file.bytes)} / ${size(file.size)} (${Math.min(100, Math.floor(100 * file.bytes / file.size))}%)` : `${file.name} — ${size(file.bytes)}`));
  element("failures").hidden = !progress.recentErrors.length;
  fillList("errors", progress.recentErrors);
}

async function poll() {
  try {
    const job = await api("/api/job");
    running = job?.status === "running";
    statusKnown = true;
    element("status").textContent = job
      ? `${job.status}: ${job.folder} - ${job.message}`
      : "No copy started since service startup.";
    showProgress(job);
  } catch (error) {
    statusKnown = false;
    element("status").textContent = `Cannot get copy status: ${error.message}`;
  } finally {
    buttons();
    setTimeout(poll, 2000);
  }
}

element("up").addEventListener("click", () => browse(current.split("/").slice(0, -1).join("/")));
element("copy").addEventListener("click", async () => {
  if (!confirm(`Copy "${current}" to the NAS? Existing files will be skipped.`)) return;
  submitting = true;
  buttons();
  element("error").textContent = "";
  try {
    await api("/api/job", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ path: current }),
    });
    running = true;
    element("status").textContent = `Copy started: ${current}`;
  } catch (error) {
    element("error").textContent = error.message;
  } finally {
    submitting = false;
    buttons();
  }
});
browse("");
poll();
