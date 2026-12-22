<!--
  @file   +page.svelte
  @brief  Analysis page, runway, forecast, budgets, subscriptions, places, FX cost and debt
  @date   2026-12-19
  @author Aryan Kashem
-->
<script lang="ts">
  import '$lib/panel.css';
  import { onMount } from 'svelte';
  import {
    getRecurring, getCashflow, getForecast, getDebts, getDailyStats, getFxCost,
    getPeriods, getCities, addPeriod, removePeriod, getBudgetMonth,
  } from '$lib/api.js';
  import { money, report, digits } from '$lib/money.svelte.js';
  import type { BudgetMonth, Cashflow, CityCost, DailyStats, Debt, ForecastReport, FxCost, PeriodCost, Series } from '$lib/types.js';

  let recurring = $state<Series[]>([]);
  let cash = $state<Cashflow | null>(null);
  let forecast = $state<ForecastReport | null>(null);
  let budget = $state<BudgetMonth | null>(null);
  let days = $state<DailyStats | null>(null);
  let fx = $state<FxCost | null>(null);
  let periods = $state<PeriodCost[]>([]);
  let cities = $state<CityCost[]>([]);
  let debts = $state<Debt[]>([]);
  let payment = $state('500');
  let loading = $state(true);
  let errors = $state<string[]>([]);
  let draft = $state({ name: '', start: '', end: '', kind: 'term' });

  /* One failing section must not blank the others */
  const load = async <T,>(f: Promise<T>, set: (v: T) => void) => {
    try { set(await f); } catch (e) { errors.push(String(e)); }
  };

  onMount(async () => {
    await Promise.all([
      load(getRecurring(), v => (recurring = v)), load(getCashflow(), v => (cash = v)),
      load(getForecast(), v => (forecast = v)), load(getBudgetMonth(), v => (budget = v)),
      load(getDailyStats(), v => (days = v)), load(getFxCost(), v => (fx = v)),
      load(getPeriods(), v => (periods = v)), load(getCities(), v => (cities = v)), payoff(),
    ]);
    loading = false;
  });

  async function payoff() {
    const minor = Math.round(Number(payment) * 10 ** digits(report.currency));
    if (minor > 0) await load(getDebts(minor), v => (debts = v));
  }

  async function savePeriod() {
    errors = [];
    await load(addPeriod(draft.name, draft.start, draft.end, draft.kind), () => (draft.name = ''));
    await load(getPeriods(), v => (periods = v));
  }

  async function dropPeriod(id: number) {
    await load(removePeriod(id), () => {});
    await load(getPeriods(), v => (periods = v));
  }

  const active = $derived(recurring.filter(r => r.active));
  const yearly = $derived(active.reduce((s, r) => s + r.yearly_report_minor, 0));
  const pct = (bps: number) => `${(bps / 100).toFixed(1)}%`;
  const month = (ym: string) =>
    new Date(+ym.slice(0, 4), +ym.slice(5) - 1).toLocaleDateString('en-CA', { month: 'short', year: 'numeric' });

  /* Current month first, then past months the same method was tried on */
  const bands = $derived.by(() => {
    if (!forecast) return [];
    const past = [...forecast.backtest].reverse().map(b => ({ ...b, dot: b.actual_minor, now: false }));
    const c = forecast.current;
    return c ? [{ ...c, dot: c.mid_minor, now: true, hit: true }, ...past] : past;
  });
  const scale = $derived(Math.max(1, ...bands.map(b => Math.max(b.high_minor, b.dot))));
  const hits = $derived(forecast?.backtest.filter(b => b.hit).length ?? 0);
</script>

<div class="panel">
  <header class="topbar">
    <h1>Analysis</h1>
    <p class="sub">Transfers excluded, totals in {report.currency}</p>
  </header>
  <div class="content">
    {#each errors as e}<p class="err">{e}</p>{/each}
    {#if loading}<p class="empty">Loading…</p>{:else}

    {#if cash}
      <section class="card">
        <h2>Cash</h2>
        <dl class="stats">
          <div><dt>Cash lasts</dt><dd>{cash.runway_tenths === null ? 'unknown' : `${(cash.runway_tenths / 10).toFixed(1)} months`}</dd>
            <dd class="note">{money(cash.liquid_minor)} after card debt, with no income</dd></div>
          <div><dt>Typical month</dt><dd>{money(cash.burn_minor)}</dd>
            <dd class="note">median of {cash.burn_months} full months, the mean is {money(cash.burn_mean_minor)}</dd></div>
          <div><dt>Savings rate</dt><dd>{cash.savings_rate_bps === null ? 'no income yet' : pct(cash.savings_rate_bps)}</dd>
            <dd class="note">of all income over the last full months</dd></div>
        </dl>
        <p class="hint">The median ignores one-off months like tuition, so it describes a normal month. When the mean is far above it, a few big payments are doing most of the spending.</p>
      </section>
    {/if}

    {#if forecast?.current}
      {@const f = forecast.current}
      <section class="card">
        <h2>{month(f.month)} will likely end near {money(f.mid_minor)}</h2>
        <p class="hint">80% of simulated month ends fall between {money(f.low_minor)} and {money(f.high_minor)}. Spent {money(f.spent_minor)} so far, {f.days_left} days left{#if f.bills.length}, {money(f.bills.reduce((s, b) => s + b.amount_minor, 0))} in known bills still due{/if}.</p>
        <div class="bands" role="table" aria-label="Forecast range by month">
          {#each bands as b}
            <div class="band" role="row" title="{month(b.month)}, range {money(b.low_minor)} to {money(b.high_minor)}, {b.now ? 'forecast' : 'actual'} {money(b.dot)}">
              <span role="cell">{month(b.month)}</span>
              <span class="track" role="cell" aria-label="{money(b.low_minor)} to {money(b.high_minor)}">
                <span class="range" class:now={b.now} style="left:{(b.low_minor / scale) * 100}%;width:{((b.high_minor - b.low_minor) / scale) * 100}%"></span>
                <span class="dot" style="left:{(b.dot / scale) * 100}%"></span>
              </span>
              <span class="num" role="cell">{money(b.dot)}</span>
              <span class="muted" role="cell">{b.now ? 'forecast' : b.hit ? 'inside' : 'missed'}</span>
            </div>
          {/each}
        </div>
        {#if forecast.backtest.length}
          <p class="hint">Bars are the range, dots the {report.currency} total. Past months were forecast from the 15th with only the data known then, and {hits} of {forecast.backtest.length} landed inside. It redraws random past days, so it cannot see a trip or tuition payment coming.</p>
        {/if}
      </section>
    {/if}

    {#if budget?.lines.length}
      <section class="card">
        <h2>Budgets, day {budget.day} of {budget.days_in_month}</h2>
        <div class="scroll"><table>
          <thead><tr><th>Category</th><th class="num">Spent</th><th class="num">Budget</th><th class="num">Used</th><th class="num">Heading for</th><th>Set by</th></tr></thead>
          <tbody>{#each budget.lines as l}
            <tr><td>{l.category}</td><td class="num">{money(l.spent_minor)}</td><td class="num">{money(l.budget_minor)}</td>
              <td class="num" class:neg={l.pct > 100}>{l.pct}%{l.pct > 100 ? ' over' : ''}</td>
              <td class="num">{l.projected_minor === null ? '' : money(l.projected_minor)}</td><td class="muted">{l.source}</td></tr>
          {/each}</tbody>
        </table></div>
      </section>
    {/if}

    <section class="card">
      <h2>Subscriptions and regular charges{#if active.length}, {money(yearly)} a year{/if}</h2>
      {#if recurring.length}
        <div class="scroll"><table>
          <thead><tr><th>Merchant</th><th class="num">Charge</th><th>How often</th><th class="num">A year</th><th>Next</th></tr></thead>
          <tbody>{#each recurring as r}
            <tr><td>{r.merchant}</td><td class="num">{money(r.amount_minor, r.currency, true)}</td><td>{r.cadence}</td>
              <td class="num">{money(r.yearly_report_minor)}</td><td>{r.next_date ?? 'stopped'}</td></tr>
          {/each}</tbody>
        </table></div>
      {:else}<p class="empty">None found. A merchant needs three evenly spaced, similar charges.</p>{/if}
    </section>

    <section class="card">
      <h2>Cost of living</h2>
      <p class="hint">Name a stretch of time to compare places per day. The second figure leaves rent out, since it is paid in lumps.</p>
      {#if periods.length}
        <div class="scroll"><table>
          <thead><tr><th>Period</th><th>Dates</th><th class="num">A day</th><th class="num">Without rent</th><th class="num">Total</th><th>Biggest, a day</th><th></th></tr></thead>
          <tbody>{#each periods as p (p.period.id)}
            <tr><td>{p.period.name}</td><td>{p.period.start_date} to {p.period.end_date}</td><td class="num">{money(p.per_day_minor)}</td>
              <td class="num">{money(p.per_day_no_rent_minor)}</td><td class="num">{money(p.total_minor)}</td>
              <td class="muted">{p.top.map(([c, v]) => `${c} ${money(v)}`).join(', ')}</td>
              <td class="num"><button class="btn" aria-label="Remove {p.period.name}" onclick={() => dropPeriod(p.period.id)}>Remove</button></td></tr>
          {/each}</tbody>
        </table></div>
      {/if}
      <div class="row divide">
        <label>Name <input bind:value={draft.name} placeholder="Madrid" /></label>
        <label>From <input type="date" bind:value={draft.start} /></label>
        <label>To <input type="date" bind:value={draft.end} /></label>
        <label>Kind <select bind:value={draft.kind}><option value="term">term</option><option value="coop">co-op</option><option value="trip">trip</option><option value="custom">other</option></select></label>
        <button class="btn" disabled={!draft.name.trim() || !draft.start || !draft.end} onclick={savePeriod}>Add period</button>
      </div>
      {#if cities.length}
        <div class="scroll divide"><table>
          <thead><tr><th>City</th><th class="num">Days with a purchase</th><th class="num">Typical such day</th><th class="num">Total</th></tr></thead>
          <tbody>{#each cities.slice(0, 10) as c}
            <tr><td>{c.city}</td><td class="num">{c.days}</td><td class="num">{money(c.median_day_minor)}</td><td class="num">{money(c.total_minor)}</td></tr>
          {/each}</tbody>
        </table></div>
        <p class="hint">City names come from the bank and some are cut short. Rent and online orders carry no city.</p>
      {/if}
    </section>

    {#if fx?.routes.length}
      <section class="card">
        <h2>What currency conversions cost</h2>
        <p class="hint">Fee and hidden spread together, against the Bank of Canada rate that day. One conversion can be off by the day's market move, so read the totals.</p>
        <div class="scroll"><table>
          <thead><tr><th>Through</th><th class="num">Conversions</th><th class="num">Sent</th><th class="num">Cost</th><th class="num">Rate</th></tr></thead>
          <tbody>{#each fx.routes as r}
            <tr><td>{r.route}</td><td class="num">{r.count}</td><td class="num">{money(r.volume_minor)}</td><td class="num">{money(r.cost_minor)}</td><td class="num">{(r.cost_bps / 100).toFixed(2)}%</td></tr>
          {/each}</tbody>
        </table></div>
      </section>
    {/if}

    {#if days}
      <section class="card">
        <h2>The top tenth of days hold {days.top_tenth_pct}% of your spending</h2>
        <p class="hint">A typical day is {money(days.median_minor)}, the average is {money(days.mean_minor)}, and nine days in ten are under {money(days.p90_minor)}. {days.zero_days} of {days.days} days had no spending.
          {#if days.weekend}
            On {days.weekend.accounts.join(', ')}, a weekday is typically {money(days.weekend.weekday_median_minor)} and a weekend day {money(days.weekend.weekend_median_minor)}.
            Chance alone would give a gap that big about {days.weekend.p_pct}% of the time, so {days.weekend.p_pct <= 5 ? 'it is likely real' : 'it could be luck'}. Accounts that only post on business days are left out.
          {/if}</p>
        <div class="scroll"><table>
          <thead><tr><th>Biggest days</th><th>Mostly</th><th class="num">Spent</th></tr></thead>
          <tbody>{#each days.worst as w}<tr><td>{w.date}</td><td>{w.top_merchant}</td><td class="num">{money(w.amount_minor)}</td></tr>{/each}</tbody>
        </table></div>
      </section>
    {/if}

    {#if debts.length}
      <section class="card">
        <h2>Debt-free date</h2>
        <div class="row"><label>Monthly payment, in the loan's currency <input inputmode="decimal" bind:value={payment} onchange={payoff} /></label></div>
        <div class="scroll divide"><table>
          <thead><tr><th>Loan</th><th class="num">Owed</th><th class="num">Interest a year</th><th>Paid off</th><th class="num">Interest paid</th></tr></thead>
          <tbody>{#each debts as d}
            <tr><td>{d.account}</td><td class="num">{money(d.owed_minor, d.currency)}</td><td class="num">{d.interest_rate_bps === null ? 'none set' : pct(d.interest_rate_bps)}</td>
              <td>{d.payoff ? `${d.payoff.date}, ${d.payoff.months} payments` : 'never, interest outgrows it'}</td>
              <td class="num">{d.payoff ? money(d.payoff.interest_minor, d.currency) : ''}</td></tr>
          {/each}</tbody>
        </table></div>
      </section>
    {/if}
    {/if}
  </div>
</div>

<style>
  .stats { display: grid; grid-template-columns: repeat(auto-fit, minmax(190px, 1fr)); gap: 18px; margin: 12px 0 14px; }
  dt { font-size: 12px; color: var(--text-2); }
  dd { font-size: 22px; font-weight: 700; color: var(--text-1); }
  dd.note { font-size: 12px; font-weight: 400; color: var(--text-3); }
  .bands { display: flex; flex-direction: column; margin-bottom: 12px; }
  .band { display: grid; grid-template-columns: 76px 1fr 96px 60px; gap: 12px; align-items: center; padding: 5px 0; font-size: 12px; color: var(--text-2); }
  .band:hover { background: var(--surface-2); }
  .track { position: relative; height: 14px; border-bottom: 1px solid var(--border-2); }
  .range { position: absolute; top: 3px; height: 8px; border-radius: 4px; background: var(--text-3); opacity: 0.5; min-width: 4px; }
  .range.now { background: var(--accent); opacity: 0.8; }
  .dot { position: absolute; top: 2px; width: 10px; height: 10px; margin-left: -5px; border-radius: 50%; background: var(--text-1); box-shadow: 0 0 0 2px var(--surface); }
</style>
