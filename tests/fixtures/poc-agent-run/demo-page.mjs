// The control page of the local demo (tools/demo.sh), served by launch.mjs on 127.0.0.1:4181.
export const demoPage = `<!doctype html>
<meta charset="utf-8"><title>Olympus demo control</title>
<style>body{font:15px system-ui;max-width:640px;margin:2rem auto}button{margin:.2rem}input{width:100%;margin:.3rem 0;padding:.3rem}pre{background:#eee;padding:.5rem;white-space:pre-wrap}</style>
<h1>Olympus demo control</h1>
<p>Портал: <a href="http://127.0.0.1:4173" target="_blank">http://127.0.0.1:4173</a></p>
<p>Стан: <b id="state">...</b></p>
<h2>Хто увійде при наступному вході</h2>
<button data-post="/identity" data-subject="owner-sub">Owner</button>
<button data-post="/identity" data-subject="observer-sub">Observer</button>
<p>Уже відкрита сесія не змінюється: відкрийте приватне вікно або видаліть cookies.</p>
<h2>Реліз</h2>
<input id="run" placeholder="Run ID або адреса сторінки погодження">
<button data-post="/qualify-release">Report tests and smoke</button>
<button data-post="/confirm-release">Confirm release</button>
<button data-post="/rollback-release">Prepare rollback</button>
<h2>Оркестратор</h2>
<button data-post="/stop-orchestrator">Stop</button>
<button data-post="/start-orchestrator">Start</button>
<button data-post="/restart-api">Restart API</button>
<h2>Telegram (замість бота)</h2>
<input id="text" placeholder="/start КОД">
<button data-post="/telegram">Send to bot</button>
<pre id="out"></pre>
<script>
const out = document.getElementById("out");
async function refresh() {
  const state = await (await fetch("/state")).json();
  document.getElementById("state").textContent = "identity " + state.subject + ", orchestrator " + state.orchestrator;
}
for (const button of document.querySelectorAll("button")) {
  button.onclick = async () => {
    out.textContent = "...";
    const input = {
      subject: button.dataset.subject,
      run: document.getElementById("run").value,
      text: document.getElementById("text").value,
    };
    const response = await fetch(button.dataset.post, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(input),
    });
    out.textContent = response.status + " " + (await response.text());
    await refresh();
  };
}
void refresh();
</script>
`;
