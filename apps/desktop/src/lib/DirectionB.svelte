<script lang="ts">
  import { netWorth, accounts, spending, recentTxns, monthLabel, totalSpent } from './mock.js';

  function fmt(n: number, currency = 'CAD') {
    const abs = Math.abs(n).toLocaleString('en-CA', { minimumFractionDigits: 0, maximumFractionDigits: 0 });
    return (n < 0 ? '−' : '+') + ' ' + currency + ' ' + abs;
  }
  function fmtPlain(n: number) {
    return Math.abs(n).toLocaleString('en-CA', { minimumFractionDigits: 0, maximumFractionDigits: 0 });
  }

  // Simple donut via SVG conic-gradient approximation using stroke-dasharray
  const r = 54;
  const circ = 2 * Math.PI * r;
  let offset = 0;
  const slices = spending.map(s => {
    const dash = (s.pct / 100) * circ;
    const slice = { color: s.color, dash, offset };
    offset += dash;
    return slice;
  });
</script>

<div class="shell">
  <nav class="sidebar">
    <div class="logo">
      <span class="logo-icon">◆</span>
      <span class="logo-text">fin</span>
    </div>
    <div class="nav-section">Overview</div>
    <a class="link active" href="/">
      <span class="icon">⊞</span> Overview
    </a>
    <a class="link" href="/">
      <span class="icon">◎</span> Spending
    </a>
    <a class="link" href="/">
      <span class="icon">≡</span> Transactions
    </a>
    <a class="link" href="/">
      <span class="icon">↗</span> Planning
    </a>
  </nav>

  <main class="content">
    <header class="topbar">
      <div>
        <h1 class="page-title">Overview</h1>
        <p class="asof">as of {netWorth.asOf}</p>
      </div>
      <button class="sync-btn">↻ Sync</button>
    </header>

    <div class="scroll-area">
      <div class="stat-row">
        <div class="stat-card hero">
          <span class="stat-label">Net Worth</span>
          <span class="stat-value {netWorth.total >= 0 ? 'pos' : 'neg'}">CAD {fmtPlain(netWorth.total)}</span>
          <div class="stat-sub">
            <span class="chip green">↑ assets {fmtPlain(netWorth.assets)}</span>
            <span class="chip red">↓ debt {fmtPlain(Math.abs(netWorth.liabilities))}</span>
          </div>
        </div>
        <div class="stat-card">
          <span class="stat-label">Spent this month</span>
          <span class="stat-value">{fmtPlain(totalSpent)}</span>
          <span class="stat-sub-label">{monthLabel}</span>
        </div>
        <div class="stat-card">
          <span class="stat-label">Student Loan</span>
          <span class="stat-value red">10,000</span>
          <span class="stat-sub-label">Province · CAD</span>
        </div>
      </div>

      <div class="grid-2">
        <div class="card">
          <div class="card-head">
            <span class="card-title">Spending breakdown</span>
            <span class="card-sub">{monthLabel}</span>
          </div>
          <div class="donut-row">
            <svg width="124" height="124" viewBox="0 0 124 124">
              <circle cx="62" cy="62" r={r} fill="none" stroke="#f1ede8" stroke-width="12" />
              {#each slices as s}
                <circle cx="62" cy="62" r={r} fill="none"
                  stroke={s.color}
                  stroke-width="12"
                  stroke-dasharray="{s.dash} {circ - s.dash}"
                  stroke-dashoffset={-s.offset}
                  transform="rotate(-90 62 62)" />
              {/each}
              <text x="62" y="58" text-anchor="middle" font-size="13" fill="#1a1a1a" font-weight="600">CAD</text>
              <text x="62" y="74" text-anchor="middle" font-size="12" fill="#1a1a1a">{fmtPlain(-totalSpent)}</text>
            </svg>
            <div class="legend">
              {#each spending as s}
                <div class="legend-row">
                  <span class="dot" style="background:{s.color}"></span>
                  <span class="legend-label">{s.category}</span>
                  <span class="legend-amt">CAD {s.amount}</span>
                </div>
              {/each}
            </div>
          </div>
        </div>

        <div class="card">
          <div class="card-head">
            <span class="card-title">Accounts</span>
          </div>
          <div class="account-list">
            {#each accounts as a}
              <div class="account-row">
                <div class="account-info">
                  <span class="account-name">{a.name}</span>
                  <span class="account-kind">{a.kind.replace('_', ' ')}</span>
                </div>
                <span class="account-bal {a.positive ? 'pos' : 'neg'}">
                  {a.cad < 0 ? '−' : ''}CAD {fmtPlain(a.cad)}
                </span>
              </div>
            {/each}
          </div>
        </div>
      </div>

      <div class="card">
        <div class="card-head">
          <span class="card-title">Recent transactions</span>
          <a class="card-link" href="/">View all →</a>
        </div>
        <div class="txn-list">
          {#each recentTxns as t}
            <div class="txn-row">
              <div class="txn-date">{t.date}</div>
              <div class="txn-info">
                <span class="txn-desc">{t.desc}</span>
                <span class="txn-cat">{t.category}</span>
              </div>
              <span class="txn-amt {t.amount >= 0 ? 'pos' : 'neg'}">
                {t.amount >= 0 ? '+' : '−'} {t.currency} {Math.abs(t.amount)}
              </span>
            </div>
          {/each}
        </div>
      </div>
    </div>
  </main>
</div>

<style>
  .shell { display: flex; height: 100vh; background: #f5f3ef; color: #1a1a1a; font-size: 14px; overflow: hidden; }

  .sidebar {
    width: 200px; flex-shrink: 0;
    background: #1a1a1a; color: #fff;
    display: flex; flex-direction: column; padding: 24px 0;
  }
  .logo { display: flex; align-items: center; gap: 8px; padding: 0 20px 28px; }
  .logo-icon { color: #d97706; font-size: 16px; }
  .logo-text { font-size: 18px; font-weight: 700; letter-spacing: 1px; }
  .nav-section { font-size: 10px; letter-spacing: 2px; text-transform: uppercase; color: #555; padding: 0 20px 8px; }
  .link { display: flex; align-items: center; gap: 10px; padding: 10px 20px; color: #888; text-decoration: none; font-size: 13px; border-radius: 0; transition: background 0.1s; }
  .link:hover { background: #252525; color: #fff; }
  .link.active { background: #252525; color: #fff; border-left: 3px solid #d97706; }
  .icon { font-size: 14px; }

  .content { flex: 1; overflow: hidden; display: flex; flex-direction: column; }
  .topbar { display: flex; align-items: center; justify-content: space-between; padding: 20px 28px; background: #fff; border-bottom: 1px solid #e8e4de; }
  .page-title { font-size: 20px; font-weight: 700; }
  .asof { font-size: 12px; color: #888; margin-top: 2px; }
  .sync-btn { background: #d97706; color: #fff; border: none; padding: 8px 16px; border-radius: 6px; font-size: 13px; cursor: pointer; font-weight: 500; }

  .scroll-area { flex: 1; overflow-y: auto; padding: 24px 28px; display: flex; flex-direction: column; gap: 20px; }

  .stat-row { display: grid; grid-template-columns: 2fr 1fr 1fr; gap: 16px; }
  .stat-card { background: #fff; border-radius: 12px; padding: 20px; display: flex; flex-direction: column; gap: 8px; box-shadow: 0 1px 3px rgba(0,0,0,.06); }
  .stat-card.hero { background: #1a1a1a; }
  .stat-label { font-size: 11px; text-transform: uppercase; letter-spacing: 1px; color: #888; }
  .hero .stat-label { color: #666; }
  .stat-value { font-size: 28px; font-weight: 700; color: #1a1a1a; }
  .hero .stat-value { color: #fff; }
  .stat-sub { display: flex; gap: 8px; }
  .stat-sub-label { font-size: 12px; color: #888; }
  .chip { font-size: 11px; padding: 3px 8px; border-radius: 20px; font-weight: 500; }
  .chip.green { background: #dcfce7; color: #16a34a; }
  .chip.red { background: #fee2e2; color: #dc2626; }
  .pos { color: #16a34a; }
  .neg, .red { color: #dc2626; }

  .grid-2 { display: grid; grid-template-columns: 1fr 1fr; gap: 20px; }
  .card { background: #fff; border-radius: 12px; padding: 20px; box-shadow: 0 1px 3px rgba(0,0,0,.06); }
  .card-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 16px; }
  .card-title { font-size: 14px; font-weight: 600; }
  .card-sub { font-size: 12px; color: #888; }
  .card-link { font-size: 12px; color: #d97706; text-decoration: none; }

  .donut-row { display: flex; align-items: center; gap: 20px; }
  .legend { flex: 1; display: flex; flex-direction: column; gap: 7px; }
  .legend-row { display: flex; align-items: center; gap: 8px; font-size: 12px; }
  .dot { width: 8px; height: 8px; border-radius: 50%; flex-shrink: 0; }
  .legend-label { flex: 1; color: #555; }
  .legend-amt { font-weight: 500; }

  .account-list { display: flex; flex-direction: column; gap: 2px; }
  .account-row { display: flex; align-items: center; justify-content: space-between; padding: 10px 0; border-bottom: 1px solid #f5f3ef; }
  .account-row:last-child { border-bottom: none; }
  .account-name { font-size: 13px; font-weight: 500; }
  .account-kind { font-size: 11px; color: #aaa; }
  .account-bal { font-size: 13px; font-weight: 600; }

  .txn-list { display: flex; flex-direction: column; }
  .txn-row { display: flex; align-items: center; gap: 16px; padding: 12px 0; border-bottom: 1px solid #f5f3ef; }
  .txn-row:last-child { border-bottom: none; }
  .txn-date { font-size: 11px; color: #aaa; width: 44px; flex-shrink: 0; }
  .txn-info { flex: 1; display: flex; flex-direction: column; gap: 2px; }
  .txn-desc { font-size: 13px; }
  .txn-cat { font-size: 11px; color: #aaa; }
  .txn-amt { font-size: 13px; font-weight: 600; white-space: nowrap; }
</style>
