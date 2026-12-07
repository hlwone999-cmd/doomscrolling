//! Design tokens (same values as the Compose theme) as CSS.

pub const CSS: &str = r#"
* { box-sizing: border-box; -webkit-tap-highlight-color: transparent; }
html, body { margin: 0; padding: 0; background: #0E1014; }
body { font-family: Inter, Roboto, "Noto Sans", system-ui, sans-serif; font-size: 16px; line-height: 24px; -webkit-text-size-adjust: 100%; }
.app {
  --bg: #F6F7F9; --surface: #FFFFFF; --surface2: #ECEFF3; --border: #DCE0E6; --border-input: #767F8C;
  --text: #12151A; --muted: #535C69; --accent: #0B6670; --on-accent: #FFFFFF; --danger: #B42318; --on-danger: #FFFFFF;
  --success: #15703E; --warning: #8A5700; --sev-low: #15703E; --sev-mid: #8A5700; --sev-high: #B3440A; --sev-over: #B42318; --on-sev: #FFFFFF;
  background: var(--bg); color: var(--text); min-height: 100vh; display: flex; flex-direction: column;
}
.app.dark {
  --bg: #0E1014; --surface: #171A20; --surface2: #21252D; --border: #2E333C; --border-input: #6E7785;
  --text: #ECEEF2; --muted: #A3ABB7; --accent: #6FD3D9; --on-accent: #0E1014; --danger: #F97066; --on-danger: #0E1014;
  --success: #4CCB8A; --warning: #F2B347; --sev-low: #4CCB8A; --sev-mid: #F2B347; --sev-high: #F58A4C; --sev-over: #F97066; --on-sev: #0E1014;
}
.screen { flex: 1; padding: 16px 16px 96px; display: flex; flex-direction: column; gap: 16px; max-width: 720px; width: 100%; margin: 0 auto; }
.screen.tight { gap: 8px; }
.screen.plain { padding-bottom: 32px; }
h1 { font-size: 24px; line-height: 32px; font-weight: 700; margin: 8px 0 0; }
h2 { font-size: 20px; line-height: 28px; font-weight: 600; margin: 0; }
.section { font-size: 14px; line-height: 20px; font-weight: 600; color: var(--muted); margin: 4px 0 -8px; text-transform: none; }
p { margin: 0; }
.muted { color: var(--muted); }
.small { font-size: 14px; line-height: 20px; }
.label { font-size: 12px; line-height: 16px; font-weight: 500; letter-spacing: .2px; }
.mono { font-family: "Roboto Mono", ui-monospace, monospace; font-size: 12px; line-height: 16px; word-break: break-word; }
.bold { font-weight: 600; }
.center { text-align: center; }
.card { background: var(--surface); border: 1px solid var(--border); border-radius: 20px; padding: 16px; }
.card.flush { padding: 4px 16px; }
.stack { display: flex; flex-direction: column; gap: 8px; }
.row { display: flex; align-items: center; gap: 12px; min-height: 48px; }
.row .grow { flex: 1; min-width: 0; }
.row.tap { cursor: pointer; }
.divided > * + * { border-top: 1px solid var(--border); }
.grid2 { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
.btn { display: inline-flex; align-items: center; justify-content: center; gap: 8px; min-height: 44px; padding: 0 20px; border-radius: 12px;
  font: inherit; font-weight: 600; font-size: 15px; border: 1px solid transparent; cursor: pointer; background: var(--accent); color: var(--on-accent); }
.btn.wide { width: 100%; min-height: 52px; }
.btn.secondary { background: transparent; color: var(--text); border-color: var(--border-input); }
.btn.ghost { background: transparent; color: var(--accent); }
.btn.danger { background: var(--danger); color: var(--on-danger); }
.btn:disabled { opacity: .45; cursor: default; }
.btns { display: flex; gap: 8px; flex-wrap: wrap; }
.link { color: var(--accent); font-weight: 600; background: none; border: 0; font: inherit; padding: 8px; cursor: pointer; }
.chev { color: var(--muted); font-size: 20px; }
.topbar { display: flex; align-items: center; gap: 4px; margin: -8px 0 0 -12px; }
.icon-btn { width: 48px; height: 48px; border: 0; background: transparent; color: var(--text); font-size: 22px; border-radius: 24px; cursor: pointer; }
.icon-btn:disabled { color: var(--muted); opacity: .5; }
.banner { display: flex; align-items: center; gap: 12px; padding: 12px 16px; border-radius: 12px; border: 1px solid var(--border); background: var(--surface2); }
.banner.warning { border-color: var(--warning); }
.banner.error { border-color: var(--danger); }
.banner .grow { flex: 1; font-size: 14px; line-height: 20px; }
.meter { width: 220px; height: 220px; border-radius: 50%; display: grid; place-items: center; margin: 8px auto 0; }
.meter-inner { width: 184px; height: 184px; border-radius: 50%; background: var(--surface); display: flex; flex-direction: column; align-items: center; justify-content: center; }
.display { font-size: 56px; line-height: 64px; font-weight: 800; font-variant-numeric: tabular-nums; }
.stat { font-size: 32px; line-height: 40px; font-weight: 700; font-variant-numeric: tabular-nums; }
.chip { display: inline-flex; align-items: center; gap: 6px; padding: 4px 12px; border-radius: 999px; font-size: 13px; font-weight: 600; color: var(--on-sev); }
.sev-low { background: var(--sev-low); } .sev-mid { background: var(--sev-mid); } .sev-high { background: var(--sev-high); } .sev-over { background: var(--sev-over); }
.fg-low { color: var(--sev-low); } .fg-mid { color: var(--sev-mid); } .fg-high { color: var(--sev-high); } .fg-over { color: var(--sev-over); }
.delta-good { color: var(--success); } .delta-bad { color: var(--danger); }
.empty { text-align: center; padding: 24px 8px; color: var(--muted); }
.empty .icon { font-size: 36px; }
.empty .title { color: var(--text); font-weight: 600; margin-top: 8px; }
.seg { display: flex; background: var(--surface2); border-radius: 12px; padding: 4px; gap: 4px; }
.seg button { flex: 1; min-height: 40px; border: 0; border-radius: 9px; background: transparent; color: var(--muted); font: inherit; font-weight: 600; font-size: 14px; cursor: pointer; }
.seg button.on { background: var(--surface); color: var(--text); box-shadow: 0 1px 3px #0002; }
.switch { appearance: none; -webkit-appearance: none; width: 52px; height: 32px; border-radius: 16px; background: var(--surface2); border: 2px solid var(--border-input); position: relative; flex: none; cursor: pointer; margin: 0; }
.switch::after { content: ""; position: absolute; top: 4px; left: 4px; width: 20px; height: 20px; border-radius: 50%; background: var(--border-input); transition: left .12s; }
.switch:checked { background: var(--accent); border-color: var(--accent); }
.switch:checked::after { left: 24px; background: var(--on-accent); }
.switch:disabled { opacity: .45; }
.radio { appearance: none; -webkit-appearance: none; width: 22px; height: 22px; border-radius: 50%; border: 2px solid var(--border-input); margin: 0; flex: none; }
.radio:checked { border-color: var(--accent); background: radial-gradient(var(--accent) 45%, transparent 50%); }
.stepper { display: flex; align-items: center; gap: 4px; }
.stepper button { width: 40px; height: 40px; border-radius: 20px; border: 1px solid var(--border-input); background: transparent; color: var(--text); font-size: 20px; cursor: pointer; }
.stepper button:disabled { opacity: .35; }
.stepper .val { min-width: 72px; text-align: center; font-weight: 600; font-size: 14px; }
input[type=range] { width: 100%; accent-color: var(--accent); }
.bar-track { height: 10px; border-radius: 999px; background: var(--surface2); overflow: hidden; }
.bar-fill { height: 10px; border-radius: 999px; }
.dots { display: flex; gap: 6px; align-items: center; }
.dot { width: 12px; height: 12px; border-radius: 50%; background: var(--surface2); }
.dot.met { background: var(--sev-low); } .dot.missed { background: var(--sev-over); }
.chart { position: relative; display: flex; align-items: flex-end; gap: 3px; height: 160px; padding-top: 8px; }
.chart .col { flex: 1; display: flex; flex-direction: column; justify-content: flex-end; align-items: stretch; height: 100%; cursor: pointer; }
.chart .bar { background: var(--accent); border-radius: 4px 4px 0 0; min-height: 2px; opacity: .85; }
.chart .col.sel .bar { opacity: 1; outline: 2px solid var(--text); }
.chart .goal { position: absolute; left: 0; right: 0; border-top: 2px dashed var(--sev-over); }
.chart-labels { display: flex; gap: 3px; }
.chart-labels span { flex: 1; text-align: center; font-size: 11px; color: var(--muted); overflow: hidden; white-space: nowrap; }
.days { display: flex; gap: 6px; }
.days button { flex: 1; height: 44px; border-radius: 22px; border: 1px solid var(--border-input); background: transparent; color: var(--text); font: inherit; font-weight: 600; }
.days button.on { background: var(--accent); color: var(--on-accent); border-color: var(--accent); }
.nav { position: fixed; left: 0; right: 0; bottom: 0; height: 72px; display: flex; background: var(--surface); border-top: 1px solid var(--border); z-index: 5; }
.nav button { flex: 1; border: 0; background: transparent; color: var(--muted); font: inherit; font-size: 12px; font-weight: 500; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 2px; cursor: pointer; }
.nav button .ic { font-size: 20px; line-height: 24px; padding: 2px 18px; border-radius: 16px; }
.nav button.on { color: var(--accent); }
.nav button.on .ic { background: var(--surface2); }
.modal-bg { position: fixed; inset: 0; background: #0008; display: flex; align-items: center; justify-content: center; padding: 24px; z-index: 10; }
.modal { background: var(--surface); border-radius: 28px; padding: 24px; max-width: 420px; width: 100%; display: flex; flex-direction: column; gap: 16px; }
.pill-preview { display: inline-flex; align-items: center; gap: 8px; padding: 6px 14px; border-radius: 18px; background: #111317; border: 1px solid #3A3F48; color: #fff; font-weight: 700; font-size: 18px; }
.pill-preview .pdot { width: 10px; height: 10px; border-radius: 50%; }
.pill-preview .ptimer { color: #B9BFC9; font-weight: 400; font-size: 13px; }
.preview-box { background: var(--surface2); border-radius: 20px; padding: 24px; display: flex; justify-content: center; }
.breathe { width: 200px; height: 200px; border-radius: 50%; background: var(--accent); opacity: .25; margin: 40px auto 8px; animation: breathe 8s ease-in-out infinite; }
@keyframes breathe { 0%, 100% { transform: scale(.6); } 50% { transform: scale(1); } }
.status-on { color: var(--success); font-weight: 600; font-size: 14px; }
pre.license { white-space: pre-wrap; margin: 0; }
"#;
