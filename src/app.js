const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const subInput = document.getElementById("sub-url");
const btnSub = document.getElementById("btn-sub");
const statusEl = document.getElementById("status");
const btnToggle = document.getElementById("btn-toggle");
const powerLabel = document.getElementById("power-label");
const speedUp = document.getElementById("speed-up");
const speedDown = document.getElementById("speed-down");
const groupNameEl = document.getElementById("group-name");
const nodeListEl = document.getElementById("node-list");
const btnTest = document.getElementById("btn-test");
const btnFastest = document.getElementById("btn-fastest");

let proxyEnabled = false;
let isTesting = false;
let currentGroup = "";
let currentNode = "";
let nodeNames = [];

function setStatus(msg) {
  statusEl.textContent = msg;
}

function formatSpeed(bytes) {
  if (bytes < 1024) return `${bytes} B/s`;
  const kb = bytes / 1024;
  if (kb < 1024) return `${kb.toFixed(1)} KB/s`;
  return `${(kb / 1024).toFixed(2)} MB/s`;
}

function renderPower() {
  btnToggle.classList.toggle("active", proxyEnabled);
  powerLabel.textContent = proxyEnabled ? "系统代理已开启" : "开启系统代理";
}

function renderDelay(name, delay) {
  const el = nodeListEl.querySelector(`[data-node="${CSS.escape(name)}"] .node-delay`);
  if (!el) return;
  el.classList.remove("good", "mid", "bad");
  if (delay === undefined) {
    el.textContent = "--";
    el.classList.add("bad");
    return;
  }
  if (delay === null) {
    el.textContent = "超时";
    el.classList.add("bad");
    return;
  }
  el.textContent = `${delay} ms`;
  if (delay < 150) el.classList.add("good");
  else if (delay <= 400) el.classList.add("mid");
  else el.classList.add("bad");
}

function renderNodes() {
  if (!nodeNames.length) {
    nodeListEl.innerHTML = `<div class="empty">暂无节点</div>`;
    return;
  }
  nodeListEl.innerHTML = nodeNames
    .map(
      (name) => `
      <div class="node-card ${name === currentNode ? "active" : ""}" data-node="${name.replace(/"/g, "&quot;")}">
        <span class="node-name" title="${name.replace(/"/g, "&quot;")}">${name.replace(/</g, "&lt;")}</span>
        <span class="node-delay">--</span>
      </div>`
    )
    .join("");

  nodeListEl.querySelectorAll(".node-card").forEach((card) => {
    card.addEventListener("click", async () => {
      const target = card.dataset.node;
      if (!currentGroup || target === currentNode) return;
      try {
        await invoke("switch_proxy", { group: currentGroup, name: target });
        currentNode = target;
        nodeListEl.querySelectorAll(".node-card").forEach((c) => {
          c.classList.toggle("active", c.dataset.node === currentNode);
        });
        setStatus(`已切换：${target}`);
      } catch (e) {
        setStatus(String(e));
      }
    });
  });
}

function setTestingState(busy) {
  isTesting = busy;
  btnTest.disabled = busy;
  btnFastest.disabled = busy;
  btnTest.textContent = busy ? "测速中" : "测速";
}

async function loadNodes() {
  try {
    const snap = await invoke("get_proxy_group");
    currentGroup = snap.group;
    currentNode = snap.current;
    nodeNames = snap.nodes;
    groupNameEl.textContent = `${currentGroup} (${nodeNames.length})`;
    renderNodes();
  } catch (e) {
    setStatus(String(e));
  }
}

listen("traffic-update", ({ payload }) => {
  speedUp.textContent = formatSpeed(payload.up || 0);
  speedDown.textContent = formatSpeed(payload.down || 0);
});

listen("latency-update", ({ payload }) => {
  renderDelay(payload.name, payload.delay);
});

btnSub.addEventListener("click", async () => {
  const url = subInput.value.trim();
  if (!url) {
    setStatus("请先粘贴订阅链接");
    return;
  }
  btnSub.disabled = true;
  setStatus("正在拉取订阅...");
  try {
    await invoke("update_subscription", { url });
    setStatus("订阅更新成功");
    if (proxyEnabled) await loadNodes();
  } catch (e) {
    setStatus(String(e));
  } finally {
    btnSub.disabled = false;
  }
});

btnToggle.addEventListener("click", async () => {
  btnToggle.disabled = true;
  const target = !proxyEnabled;
  setStatus(target ? "正在启动内核并接管代理..." : "正在恢复系统代理...");
  try {
    proxyEnabled = await invoke("toggle_proxy", { enable: target });
    renderPower();
    if (proxyEnabled) {
      setStatus("代理已连接");
      await loadNodes();
    } else {
      setStatus("已关闭并恢复系统代理");
    }
  } catch (e) {
    setStatus(String(e));
  } finally {
    btnToggle.disabled = false;
  }
});

btnTest.addEventListener("click", async () => {
  if (isTesting || !nodeNames.length) return;
  setTestingState(true);
  nodeNames.forEach((n) => renderDelay(n, undefined));
  setStatus("正在并发测速...");
  try {
    await invoke("test_all_delays", { nodes: nodeNames });
    setStatus("测速完成");
  } catch (e) {
    setStatus(String(e));
  } finally {
    setTestingState(false);
  }
});

btnFastest.addEventListener("click", async () => {
  if (isTesting || !nodeNames.length) return;
  setTestingState(true);
  nodeNames.forEach((n) => renderDelay(n, undefined));
  setStatus("正在测速并挑选最快节点...");
  try {
    const best = await invoke("select_fastest_and_switch", {
      group: currentGroup,
      nodes: nodeNames,
    });
    if (best) {
      currentNode = best.name;
      nodeListEl.querySelectorAll(".node-card").forEach((c) => {
        c.classList.toggle("active", c.dataset.node === currentNode);
      });
      setStatus(`已选最快：${best.name} (${best.delay} ms)`);
    } else {
      setStatus("全部节点超时，未切换");
    }
  } catch (e) {
    setStatus(String(e));
  } finally {
    setTestingState(false);
  }
});

(async () => {
  try {
    const init = await invoke("get_init_state");
    subInput.value = init.subscription_url || "";
    proxyEnabled = init.proxy_enabled;
    renderPower();
    if (init.running) await loadNodes();
    else if (init.has_config) setStatus("已有本地配置，点击开启即可");
  } catch (e) {
    setStatus(String(e));
  }
})();
