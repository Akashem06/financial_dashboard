<script lang="ts">
  import { netWorth, accounts, spending, recentTxns, monthLabel, totalSpent } from './mock.js';

  function fmt(n: number, currency = 'CAD') {
    const abs = Math.abs(n).toLocaleString('en-CA', { minimumFractionDigits: 0, maximumFractionDigits: 0 });
    return (n < 0 ? '−' : '') + currency + ' ' + abs;
  }
</script>

<div class="shell">
  <nav class="sidebar">
    <div class="logo">fin</div>
    <a class="link active" href="/">overview</a>
    <a class="link" href="/">spending</a>
    <a class="link" href="/">transactions</a>
    <a class="link" href="/">planning</a>
    <div class="spacer"></div>
    <span class="meta">data/fin.db</span>
  </nav>

  <main class="content">
    <header class="topbar">
      <span class="page-title">overview</span>
      <span class="asof">as of {netWorth.asOf}</span>
    </header>

    <section class="hero-row">
      <div class="stat-block">
        <span class="label">net worth</span>
        <span class="value {netWorth.total >= 0 ? 'pos' : 'neg'}">{fmt(netWorth.total)}</span>
      </div>
      <div class="divider-v"></div>
      <div class="stat-block">
        <span class="label">assets</span>
        <span class="value pos">{fmt(netWorth.assets)}</span>
      </div>
      <div class="divider-v"></div>
      <div class="stat-block">
        <span class="label">liabilities</span>
        <span class="value neg">{fmt(netWorth.liabilities)}</span>
      </div>
      <div class="divider-v"></div>
      <div class="stat-block">
        <span class="label">spent {monthLabel.split(' ')[0].toLowerCase()}</span>
        <span class="value">{fmt(-totalSpent)}</span>
      </div>
    </section>

    <div class="grid-2">
      <section class="panel">
        <div class="panel-head">accounts</div>
        <table class="data-table">
          <thead>
            <tr><th>account</th><th>curr</th><th class="r">native</th><th class="r">cad</th></tr>
          </thead>
          <tbody>
            {#each accounts as a}
              <tr class={a.positive ? '' : 'row-neg'}>
                <td>{a.name}</td>
                <td class="dim">{a.currency}</td>
                <td class="r mono {a.positive ? 'pos' : 'neg'}">{a.native.toLocaleString()}</td>
                <td class="r mono {a.positive ? 'pos' : 'neg'}">{a.cad.toLocaleString()}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </section>

      <section class="panel">
        <div class="panel-head">spending · {monthLabel}</div>
        <div class="bar-list">
          {#each spending as s}
            <div class="bar-row">
              <span class="bar-label">{s.category}</span>
              <div class="bar-track">
                <div class="bar-fill" style="width: {s.pct}%; background: {s.color}"></div>
              </div>
              <span class="bar-amt mono">{fmt(-s.amount)}</span>
            </div>
          {/each}
        </div>
      </section>
    </div>

    <section class="panel">
      <div class="panel-head">recent transactions</div>
      <table class="data-table">
        <thead>
          <tr><th>date</th><th>description</th><th>category</th><th class="r">amount</th></tr>
        </thead>
        <tbody>
          {#each recentTxns as t}
            <tr>
              <td class="dim mono">{t.date}</td>
              <td>{t.desc}</td>
              <td class="dim">{t.category}</td>
              <td class="r mono {t.amount >= 0 ? 'pos' : 'neg'}">{t.currency} {Math.abs(t.amount)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </section>
  </main>
</div>

<style>
  .shell { display: flex; height: 100vh; background: #0a0a0b; color: #c9c9cc; font-size: 13px; overflow: hidden; }

  .sidebar {
    width: 160px; flex-shrink: 0;
    background: #0f0f11; border-right: 1px solid #1e1e22;
    display: flex; flex-direction: column; padding: 20px 0; gap: 2px;
  }
  .logo { font-family: 'Courier New', monospace; font-size: 18px; font-weight: 700; color: #8b5cf6; padding: 0 20px 20px; letter-spacing: 2px; }
  .link { display: block; padding: 7px 20px; color: #666; text-decoration: none; font-family: 'Courier New', monospace; font-size: 12px; letter-spacing: 0.5px; border-left: 2px solid transparent; }
  .link:hover { color: #c9c9cc; }
  .link.active { color: #8b5cf6; border-left-color: #8b5cf6; }
  .spacer { flex: 1; }
  .meta { padding: 0 20px; font-size: 10px; color: #333; font-family: 'Courier New', monospace; }

  .content { flex: 1; overflow-y: auto; display: flex; flex-direction: column; }
  .topbar { display: flex; align-items: center; justify-content: space-between; padding: 16px 24px; border-bottom: 1px solid #1e1e22; }
  .page-title { font-family: 'Courier New', monospace; font-size: 12px; letter-spacing: 2px; color: #555; }
  .asof { font-size: 11px; color: #333; }

  .hero-row {
    display: flex; padding: 24px; gap: 0; border-bottom: 1px solid #1a1a1e;
  }
  .stat-block { flex: 1; display: flex; flex-direction: column; gap: 6px; padding: 0 24px; }
  .stat-block:first-child { padding-left: 0; }
  .divider-v { width: 1px; background: #1e1e22; }
  .label { font-size: 10px; letter-spacing: 1.5px; color: #444; text-transform: uppercase; font-family: 'Courier New', monospace; }
  .value { font-family: 'Courier New', monospace; font-size: 20px; font-weight: 600; color: #c9c9cc; }
  .pos { color: #22c55e; }
  .neg { color: #ef4444; }

  .grid-2 { display: grid; grid-template-columns: 1fr 1fr; gap: 1px; background: #1a1a1e; padding: 0; }
  .panel { background: #0a0a0b; padding: 20px 24px; }
  .panel-head { font-size: 10px; letter-spacing: 2px; text-transform: uppercase; color: #444; font-family: 'Courier New', monospace; margin-bottom: 16px; }

  .data-table { width: 100%; border-collapse: collapse; }
  .data-table th { text-align: left; font-size: 10px; letter-spacing: 1px; color: #333; text-transform: uppercase; padding: 0 0 10px; border-bottom: 1px solid #1a1a1e; }
  .data-table td { padding: 8px 0; border-bottom: 1px solid #111113; font-size: 12px; }
  .data-table .r { text-align: right; }
  .mono { font-family: 'Courier New', monospace; }
  .dim { color: #555; }
  .row-neg td { opacity: 0.7; }

  .bar-list { display: flex; flex-direction: column; gap: 10px; }
  .bar-row { display: grid; grid-template-columns: 110px 1fr 90px; align-items: center; gap: 10px; }
  .bar-label { font-size: 11px; color: #666; }
  .bar-track { background: #1a1a1e; height: 3px; border-radius: 2px; }
  .bar-fill { height: 3px; border-radius: 2px; }
  .bar-amt { font-family: 'Courier New', monospace; font-size: 11px; color: #555; text-align: right; }
</style>
