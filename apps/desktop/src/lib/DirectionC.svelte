<script lang="ts">
  import { netWorth, accounts, spending, recentTxns, monthLabel, totalSpent } from './mock.js';

  function fmt(n: number, currency = 'CAD') {
    return (n < 0 ? '−' : '') + currency + ' ' +
      Math.abs(n).toLocaleString('en-CA', { minimumFractionDigits: 0, maximumFractionDigits: 0 });
  }
</script>

<div class="shell">
  <div class="page">
    <header class="doc-header">
      <div class="header-left">
        <span class="wordmark">fin</span>
        <nav class="inline-nav">
          <a href="/" class="nav-item active">Overview</a>
          <a href="/" class="nav-item">Spending</a>
          <a href="/" class="nav-item">Transactions</a>
          <a href="/" class="nav-item">Planning</a>
        </nav>
      </div>
      <span class="asof-pill">{netWorth.asOf}</span>
    </header>

    <div class="doc-body">
      <div class="doc-section">
        <div class="eyebrow">Net Worth</div>
        <div class="big-number {netWorth.total >= 0 ? 'pos' : 'neg'}">{fmt(netWorth.total)}</div>
        <div class="sub-row">
          <span class="sub-item">Assets <strong class="green">{fmt(netWorth.assets)}</strong></span>
          <span class="sep">·</span>
          <span class="sub-item">Liabilities <strong class="red">{fmt(netWorth.liabilities)}</strong></span>
        </div>
      </div>

      <hr class="divider" />

      <div class="two-col">
        <div class="col">
          <div class="section-head">Spending · {monthLabel}</div>
          <p class="prose">You've spent <strong>{fmt(-totalSpent)}</strong> across {spending.length} categories this month.</p>
          <div class="hbar-list">
            {#each spending as s}
              <div class="hbar-row">
                <span class="hbar-label">{s.category}</span>
                <div class="hbar-track">
                  <div class="hbar-fill" style="width:{s.pct}%; background:{s.color}; opacity:0.85"></div>
                </div>
                <span class="hbar-num">{fmt(-s.amount)}</span>
              </div>
            {/each}
          </div>
        </div>

        <div class="col">
          <div class="section-head">Accounts</div>
          <div class="acct-block">
            <div class="acct-group-label">Assets</div>
            {#each accounts.filter(a => a.positive) as a}
              <div class="acct-row">
                <span class="acct-name">{a.name}</span>
                <span class="acct-num green">{fmt(a.cad)}</span>
              </div>
            {/each}
            <div class="acct-group-label mt">Liabilities</div>
            {#each accounts.filter(a => !a.positive) as a}
              <div class="acct-row">
                <span class="acct-name">{a.name}</span>
                <span class="acct-num red">{fmt(a.cad)}</span>
              </div>
            {/each}
          </div>
        </div>
      </div>

      <hr class="divider" />

      <div class="section-head">Recent transactions</div>
      <table class="doc-table">
        <thead>
          <tr>
            <th>Date</th>
            <th>Description</th>
            <th>Category</th>
            <th>Amount</th>
          </tr>
        </thead>
        <tbody>
          {#each recentTxns as t}
            <tr>
              <td class="date-cell">{t.date}</td>
              <td>{t.desc}</td>
              <td><span class="cat-badge">{t.category}</span></td>
              <td class="amt-cell {t.amount >= 0 ? 'green' : 'red'}">
                {t.amount >= 0 ? '+' : '−'} {t.currency} {Math.abs(t.amount)}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </div>
</div>

<style>
  @import url('https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600;700&display=swap');

  .shell { min-height: 100vh; background: #faf9f7; display: flex; justify-content: center; }
  .page { width: 100%; max-width: 900px; padding: 0 40px 60px; }

  .doc-header {
    display: flex; align-items: center; justify-content: space-between;
    padding: 24px 0 20px;
    border-bottom: 2px solid #1a1a1a;
    margin-bottom: 40px;
  }
  .header-left { display: flex; align-items: center; gap: 32px; }
  .wordmark { font-size: 20px; font-weight: 800; letter-spacing: -0.5px; color: #1a1a1a; }
  .inline-nav { display: flex; gap: 4px; }
  .nav-item { font-size: 13px; padding: 5px 12px; border-radius: 6px; text-decoration: none; color: #666; font-weight: 500; }
  .nav-item:hover { background: #f0ece6; color: #1a1a1a; }
  .nav-item.active { background: #1a1a1a; color: #fff; }
  .asof-pill { font-size: 12px; color: #888; background: #f0ece6; padding: 5px 12px; border-radius: 20px; }

  .doc-body { font-family: 'Inter', system-ui, sans-serif; }

  .doc-section { margin-bottom: 32px; }
  .eyebrow { font-size: 11px; letter-spacing: 2px; text-transform: uppercase; color: #aaa; margin-bottom: 8px; font-weight: 500; }
  .big-number { font-size: 52px; font-weight: 700; letter-spacing: -2px; color: #1a1a1a; line-height: 1; margin-bottom: 12px; }
  .pos { color: #1a1a1a; }
  .neg { color: #dc2626; }
  .sub-row { display: flex; align-items: center; gap: 12px; }
  .sub-item { font-size: 14px; color: #666; }
  .sep { color: #ccc; }
  .green { color: #16a34a; }
  .red { color: #dc2626; }

  .divider { border: none; border-top: 1px solid #e8e4de; margin: 36px 0; }

  .two-col { display: grid; grid-template-columns: 1fr 1fr; gap: 48px; }
  .col { }
  .section-head { font-size: 13px; font-weight: 700; text-transform: uppercase; letter-spacing: 1.5px; color: #aaa; margin-bottom: 16px; }
  .prose { font-size: 14px; color: #555; line-height: 1.6; margin-bottom: 20px; }

  .hbar-list { display: flex; flex-direction: column; gap: 12px; }
  .hbar-row { display: grid; grid-template-columns: 100px 1fr 90px; align-items: center; gap: 12px; }
  .hbar-label { font-size: 13px; color: #444; }
  .hbar-track { background: #edeae6; height: 6px; border-radius: 3px; }
  .hbar-fill { height: 6px; border-radius: 3px; }
  .hbar-num { font-size: 13px; font-weight: 500; text-align: right; }

  .acct-group-label { font-size: 11px; letter-spacing: 1px; text-transform: uppercase; color: #bbb; margin-bottom: 8px; font-weight: 600; }
  .mt { margin-top: 20px; }
  .acct-block { display: flex; flex-direction: column; gap: 2px; }
  .acct-row { display: flex; justify-content: space-between; align-items: center; padding: 7px 0; border-bottom: 1px solid #f0ece6; }
  .acct-row:last-child { border-bottom: none; }
  .acct-name { font-size: 13px; color: #333; }
  .acct-num { font-size: 13px; font-weight: 600; }

  .doc-table { width: 100%; border-collapse: collapse; font-size: 13px; }
  .doc-table th { text-align: left; font-size: 11px; letter-spacing: 1px; text-transform: uppercase; color: #aaa; padding: 0 12px 12px 0; border-bottom: 2px solid #1a1a1a; font-weight: 600; }
  .doc-table td { padding: 12px 12px 12px 0; border-bottom: 1px solid #edeae6; vertical-align: middle; }
  .date-cell { color: #aaa; white-space: nowrap; }
  .amt-cell { font-weight: 600; white-space: nowrap; }
  .cat-badge { background: #f0ece6; color: #666; font-size: 11px; padding: 3px 8px; border-radius: 4px; }
</style>
