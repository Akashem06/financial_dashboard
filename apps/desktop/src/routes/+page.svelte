<script lang="ts">
  import { onMount } from 'svelte';
  import { amount, report } from '$lib/money.svelte.js';
  import { getNetWorth, getSpending, getTransactions, getNetWorthHistory, wiseSync, monthRange } from '$lib/api.js';
  import type { NetWorth, CategorySpend, TxnRow, NetWorthPoint } from '$lib/types.js';

  const CATEGORY_COLORS: Record<string, string> = {
    Restaurants: '#f59e0b', Groceries: '#10b981', Transport: '#3b82f6',
    Shopping: '#8b5cf6', Subscriptions: '#6366f1', Health: '#ec4899',
    Travel: '#14b8a6', Education: '#f97316', Rent: '#ef4444',
    Income: '#22c55e', Investment: '#0ea5e9', Family: '#a78bfa',
    Fees: '#94a3b8', Transfer: '#d1d5db', Other: '#9ca3af',
  };
  function colorFor(cat: string): string {
    return CATEGORY_COLORS[cat] ?? '#9ca3af';
  }

  const now = new Date();
  const { start: monthStart, end: monthEnd } = monthRange(now.getFullYear(), now.getMonth() + 1);
  const monthLabel = now.toLocaleDateString('en-CA', { month: 'long', year: 'numeric' });
  const today = now.toLocaleDateString('en-CA', { year: 'numeric', month: 'long', day: 'numeric' });

  let nw = $state<NetWorth | null>(null);
  let spendRows = $state<CategorySpend[]>([]);
  let txns = $state<TxnRow[]>([]);
  let nwHistory = $state<NetWorthPoint[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);

  onMount(async () => {
    try {
      const histEnd = now.toISOString().slice(0, 10);
      const histStart = new Date(now.getFullYear() - 1, now.getMonth(), 1).toISOString().slice(0, 10);
      const [a, b, c, d] = await Promise.all([
        getNetWorth(),
        getSpending(monthStart, monthEnd),
        getTransactions({ limit: 5, offset: 0 }),
        getNetWorthHistory(histStart, histEnd),
      ]);
      nw = a;
      spendRows = b;
      txns = c;
      nwHistory = d;
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  });

  // ── Net worth history chart ───────────────────────────────────────────────────
  const NW_W = 600, NW_H = 100, NW_PAD_B = 18, NW_PAD_T = 6;
  const nwChartH = NW_H - NW_PAD_B - NW_PAD_T;

  const nwChart = $derived.by(() => {
    if (nwHistory.length < 2) return null;
    const vals = nwHistory.map(p => p.net_worth_report_minor);
    const minV = Math.min(...vals);
    const maxV = Math.max(...vals);
    const span = maxV - minV || 1;
    const n = nwHistory.length;
    const slot = NW_W / n;
    const xy = nwHistory.map((p, i) => {
      const x = i * slot + slot / 2;
      const y = NW_PAD_T + nwChartH * (1 - (p.net_worth_report_minor - minV) / span);
      return `${x},${y}`;
    });
    /* Extrapolated points form a prefix, draw them dashed and join to the first known point */
    const lastPartial = nwHistory.map(p => p.partial).lastIndexOf(true);
    const points = xy.slice(Math.max(lastPartial, 0)).join(' ');
    const partialPoints = lastPartial >= 0 ? xy.slice(0, lastPartial + 1).join(' ') : null;
    // Zero line y (if zero is within range)
    const zeroY = minV < 0 && maxV > 0
      ? NW_PAD_T + nwChartH * (1 - (0 - minV) / span)
      : null;
    const latest = vals[vals.length - 1];
    const isPos = latest >= 0;
    return { points, partialPoints, zeroY, isPos, slot, entries: nwHistory };
  });

  function fmtNative(minor: number, currency: string): string {
    if (currency === report.currency) return '';
    return `${currency} ${amount(minor, currency, true)} · `;
  }

  // Donut
  const R = 54, CIRC = 2 * Math.PI * R;
  const totalSpendMinor = $derived(spendRows.reduce((s, r) => s + r.amount_report_minor, 0));
  const slices = $derived.by(() => {
    if (totalSpendMinor === 0) return [];
    let off = 0;
    return spendRows.map(s => {
      const pct = s.amount_report_minor / totalSpendMinor;
      const len = pct * CIRC;
      const sl = { ...s, len, off, color: colorFor(s.category) };
      off += len;
      return sl;
    });
  });

  const loans = $derived((nw?.accounts ?? []).filter(a => a.kind === 'loan' && a.balance_report < 0));
  const owed = $derived(loans.reduce((s, a) => s + a.balance_report, 0));

  let syncing = $state(false);
  let syncMsg = $state<string | null>(null);

  async function handleSync() {
    syncing = true;
    syncMsg = null;
    try {
      const msg = await wiseSync();
      syncMsg = msg;
      // Reload data after sync
      const [a, b, c] = await Promise.all([
        getNetWorth(),
        getSpending(monthStart, monthEnd),
        getTransactions({ limit: 5, offset: 0 }),
      ]);
      nw = a; spendRows = b; txns = c;
    } catch (e) {
      syncMsg = `Sync failed: ${e}`;
    } finally {
      syncing = false;
    }
  }
</script>

<div class="page">
  <header class="topbar">
    <div>
      <h1 class="page-title">Overview</h1>
      <p class="page-sub">as of {today}</p>
    </div>
    <div style="display:flex;flex-direction:column;align-items:flex-end;gap:4px">
      <button class="btn-primary" onclick={handleSync} disabled={syncing}>
        {syncing ? '⟳ Syncing…' : '↻ Sync Wise'}
      </button>
      {#if syncMsg}<span style="font-size:11px;color:var(--text-muted)">{syncMsg}</span>{/if}
    </div>
  </header>

  <div class="content">
    {#if loading}
      <p class="loading">Loading…</p>
    {:else if error}
      <p class="loading" style="color:var(--neg)">Error: {error}</p>
    {:else}
      <!-- Top stats -->
      <div class="stats-row">
        <div class="stat-card dark">
          <span class="stat-label">Net Worth</span>
          <span class="stat-big mono {nw && nw.net_worth_report >= 0 ? 'pos' : 'neg'}">
            {nw && nw.net_worth_report < 0 ? '−' : ''}{report.currency} {nw ? amount(nw.net_worth_report) : '—'}
          </span>
          <p class="stat-hint-light">
            {nw && nw.net_worth_report < 0 ? 'You owe more than you hold' : 'Assets exceed liabilities'}
          </p>
        </div>
        <div class="stat-card">
          <span class="stat-label">Spent · {monthLabel}</span>
          <span class="stat-big-2 mono">{report.currency} {amount(totalSpendMinor)}</span>
          <span class="stat-hint">this month</span>
        </div>
        <div class="stat-card accent-border">
          <span class="stat-label">Loans remaining</span>
          <span class="stat-big-2 mono neg">
            {loans.length ? `${report.currency} ${amount(owed)}` : 'None'}
          </span>
          <span class="stat-hint">{loans.map(a => a.name).join(', ') || 'no loans'}</span>
        </div>
      </div>

      <!-- Net worth history -->
      {#if nwChart}
        <div class="card nw-history-card">
          <div class="card-head">
            <span class="card-title">Net worth · 12 months</span>
            <span class="card-meta nw-latest {nwChart.isPos ? 'pos' : 'neg'}">
              {nwHistory[nwHistory.length - 1]?.net_worth_report_minor != null
                ? (nwHistory[nwHistory.length - 1].net_worth_report_minor < 0 ? '−' : '+') + report.currency + ' ' + amount(nwHistory[nwHistory.length - 1].net_worth_report_minor)
                : ''}
            </span>
          </div>
          <svg viewBox="0 0 {NW_W} {NW_H}" class="nw-chart">
            {#if nwChart.zeroY !== null}
              <line x1="0" y1={nwChart.zeroY} x2={NW_W} y2={nwChart.zeroY}
                    stroke="var(--border)" stroke-width="1" stroke-dasharray="4 3" />
            {/if}
            {#if nwChart.partialPoints}
              <polyline points={nwChart.partialPoints} fill="none"
                        stroke="var(--text-3)" stroke-width="1.5"
                        stroke-dasharray="4 3" stroke-linejoin="round" />
            {/if}
            <polyline points={nwChart.points} fill="none"
                      stroke={nwChart.isPos ? 'var(--pos)' : 'var(--neg)'}
                      stroke-width="2" stroke-linejoin="round" />
            {#each nwChart.entries as p, i}
              <text x={i * nwChart.slot + nwChart.slot / 2}
                    y={NW_H - 3} text-anchor="middle" class="nw-label">
                {p.snapshot_date.slice(5, 7)}/{p.snapshot_date.slice(2, 4)}
              </text>
            {/each}
          </svg>
          {#if nwChart.partialPoints}
            <p class="nw-note">Dashed months hold an account's earliest known balance flat. Add an older balance to firm them up.</p>
          {/if}
        </div>
      {/if}

      <!-- Middle grid -->
      <div class="grid-2">
        <!-- Spending donut -->
        <div class="card">
          <div class="card-head">
            <span class="card-title">Spending breakdown</span>
            <a href="/spending" class="card-link">more detail →</a>
          </div>
          {#if spendRows.length === 0}
            <p class="empty">No transactions this month.</p>
          {:else}
            <div class="donut-wrap">
              <svg width="130" height="130" viewBox="0 0 130 130" class="donut">
                <circle cx="65" cy="65" r={R} fill="none" stroke="var(--border)" stroke-width="13"/>
                {#each slices as s}
                  <circle cx="65" cy="65" r={R}
                    fill="none" stroke={s.color} stroke-width="13"
                    stroke-dasharray="{s.len} {CIRC - s.len}"
                    stroke-dashoffset={-s.off}
                    transform="rotate(-90 65 65)"
                  />
                {/each}
                <text x="65" y="61" text-anchor="middle" font-size="11" fill="var(--text-3)" font-family="system-ui">Total</text>
                <text x="65" y="78" text-anchor="middle" font-size="15" fill="var(--text-1)" font-weight="700" font-family="system-ui">{amount(totalSpendMinor)}</text>
              </svg>
              <div class="legend">
                {#each spendRows.slice(0, 7) as s}
                  <div class="legend-row">
                    <span class="dot" style="background:{colorFor(s.category)}"></span>
                    <span class="legend-cat">{s.category}</span>
                    <span class="legend-amt">{report.currency} {amount(s.amount_report_minor)}</span>
                  </div>
                {/each}
              </div>
            </div>
          {/if}
        </div>

        <!-- Balances -->
        <div class="card">
          <div class="card-head">
            <span class="card-title">Balances</span>
            <span class="card-meta">all accounts</span>
          </div>
          <div class="balance-list">
            {#each (nw?.accounts ?? []) as a}
              <div class="balance-row" class:zero={a.balance_report === 0}>
                <div class="bal-left">
                  <span class="bal-name">{a.name}</span>
                  <span class="bal-meta">{fmtNative(a.balance_native, a.currency)}{a.kind.replace('_', ' ')}</span>
                </div>
                <span class="bal-num mono" class:pos={a.balance_report > 0} class:neg={a.balance_report < 0} class:zero-num={a.balance_report === 0}>
                  {a.balance_report < 0 ? '−' : a.balance_report === 0 ? '' : '+'}{report.currency} {amount(a.balance_report)}
                </span>
              </div>
            {/each}
            {#if nw}
              <div class="balance-total">
                <span>Net total</span>
                <span class:pos={nw.net_worth_report > 0} class:neg={nw.net_worth_report < 0}>
                  {nw.net_worth_report < 0 ? '−' : '+'}{report.currency} {amount(nw.net_worth_report)}
                </span>
              </div>
            {/if}
          </div>
        </div>
      </div>

      <!-- Recent transactions -->
      <div class="card">
        <div class="card-head">
          <span class="card-title">Recent transactions</span>
          <a href="/transactions" class="card-link">View all →</a>
        </div>
        <table class="txn-table">
          <thead>
            <tr>
              <th>Date</th>
              <th>Description</th>
              <th>Account</th>
              <th>Category</th>
              <th class="r">Amount</th>
            </tr>
          </thead>
          <tbody>
            {#each txns as t}
              <tr>
                <td class="date">{t.posted_date}</td>
                <td class="desc">{t.description_raw}</td>
                <td class="meta">{t.account_name}</td>
                <td><span class="badge">{t.category ?? 'Uncategorized'}</span></td>
                <td class="r amt mono {t.amount_minor >= 0 ? 'pos' : 'neg'}">
                  {t.amount_minor >= 0 ? '+' : '−'} {t.currency} {amount(t.amount_minor, t.currency, true)}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </div>
</div>

<style>
  .page { display: flex; flex-direction: column; height: 100%; overflow: hidden; }
  .topbar { display: flex; align-items: center; justify-content: space-between; padding: 20px 28px; background: var(--surface); border-bottom: 1px solid var(--border); flex-shrink: 0; }
  .page-title { font-size: 20px; font-weight: 700; }
  .page-sub   { font-size: 12px; color: var(--text-3); margin-top: 1px; }
  .btn-primary { background: var(--accent); color: #fff; border: none; padding: 8px 18px; border-radius: var(--r-sm); font-size: 13px; font-weight: 500; transition: background .12s; cursor: pointer; }
  .btn-primary:hover { background: var(--accent-h); }
  .loading { color: var(--text-3); padding: 40px 0; text-align: center; }
  .empty { color: var(--text-3); font-size: 13px; padding: 20px 0; }

  .content { flex: 1; overflow-y: auto; padding: 24px 28px; display: flex; flex-direction: column; gap: 20px; }

  .stats-row { display: grid; grid-template-columns: 2fr 1fr 1fr; gap: 16px; }
  .stat-card { background: var(--surface); border-radius: var(--r); padding: 20px 22px; display: flex; flex-direction: column; gap: 7px; box-shadow: var(--shadow); }
  .stat-card.dark { background: var(--sidebar); }
  .stat-card.accent-border { border-left: 4px solid var(--neg); }
  .stat-label { font-size: 11px; text-transform: uppercase; letter-spacing: 1px; color: var(--text-3); font-weight: 500; }
  .stat-card.dark .stat-label { color: #555; }
  .stat-big   { font-size: 32px; font-weight: 800; letter-spacing: -0.5px; }
  .stat-big-2 { font-size: 26px; font-weight: 700; letter-spacing: -0.3px; }
  .stat-hint  { font-size: 12px; color: var(--text-3); }
  .stat-hint-light { font-size: 12px; color: #555; }
  .pos { color: var(--pos); }
  .neg { color: var(--neg); }

  .grid-2 { display: grid; grid-template-columns: 1fr 1fr; gap: 20px; }
  .card { background: var(--surface); border-radius: var(--r); padding: 22px 24px; box-shadow: var(--shadow); }
  .card-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 18px; }
  .card-title { font-size: 14px; font-weight: 600; }
  .card-meta  { font-size: 12px; color: var(--text-3); }
  .card-link  { font-size: 12px; color: var(--accent); font-weight: 500; }
  .card-link:hover { color: var(--accent-h); }

  .nw-history-card { padding: 18px 24px 12px; }
  .nw-latest { font-size: 13px; font-weight: 600; }
  .nw-chart { width: 100%; display: block; }
  :global(.nw-label) { font-size: 8px; fill: var(--text-3); font-family: system-ui, sans-serif; }

  .donut-wrap { display: flex; align-items: center; gap: 24px; }
  .legend { flex: 1; display: flex; flex-direction: column; gap: 8px; }
  .legend-row { display: flex; align-items: center; gap: 8px; }
  .dot { width: 8px; height: 8px; border-radius: 50%; flex-shrink: 0; }
  .legend-cat { flex: 1; font-size: 12.5px; color: var(--text-2); }
  .legend-amt { font-size: 12.5px; font-weight: 500; }

  .balance-list { display: flex; flex-direction: column; }
  .balance-row { display: flex; justify-content: space-between; align-items: center; padding: 9px 0; border-bottom: 1px solid var(--border-2); }
  .balance-row.zero { opacity: 0.45; }
  .bal-left { display: flex; flex-direction: column; gap: 2px; }
  .bal-name { font-size: 13px; font-weight: 500; }
  .bal-meta { font-size: 11px; color: var(--text-3); }
  .bal-num { font-size: 13px; font-weight: 600; white-space: nowrap; }
  .zero-num { color: var(--text-3); }
  .balance-total { display: flex; justify-content: space-between; align-items: center; padding: 11px 0 4px; font-weight: 700; font-size: 14px; border-top: 2px solid var(--border); margin-top: 2px; }

  .txn-table { width: 100%; border-collapse: collapse; }
  .txn-table th { text-align: left; font-size: 11px; text-transform: uppercase; letter-spacing: 1px; color: var(--text-3); font-weight: 600; padding: 0 0 12px; border-bottom: 1px solid var(--border); }
  .txn-table th.r, .txn-table td.r { text-align: right; }
  .txn-table td { padding: 11px 0; border-bottom: 1px solid var(--border-2); font-size: 13px; vertical-align: middle; }
  .txn-table tr:last-child td { border-bottom: none; }
  .date, .meta { color: var(--text-3); white-space: nowrap; }
  .badge { background: var(--surface-2); border: 1px solid var(--border); color: var(--text-2); font-size: 11px; padding: 2px 8px; border-radius: 4px; white-space: nowrap; }
  .amt { font-weight: 600; white-space: nowrap; }
  .nw-note { font-size: 11px; color: var(--text-3); margin-top: 6px; }
</style>
