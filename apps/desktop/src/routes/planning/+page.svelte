<script lang="ts">
  import { onMount } from 'svelte';
  import { money, report, toReport as convert } from '$lib/money.svelte.js';
  import {
    getAllPlanSummaries, createOrUpdatePlan, deleteIncomePlan,
    getPlanExpenses, upsertPlanExpense, deletePlanExpense,
    getPlanSummary, getPlanVsActual, getDbInfo,
  } from '$lib/api.js';
  import type { IncomePlan, PlanExpense, PlanSummary, PlanVsActual } from '$lib/types.js';
  import type { PlanWithSummary } from '$lib/api.js';

  // ── State ──────────────────────────────────────────────────────────────────
  let allRows    = $state<PlanWithSummary[]>([]);
  let selectedId = $state<number | null>(null);
  let expenses   = $state<PlanExpense[]>([]);
  let vsActual   = $state<PlanVsActual[]>([]);
  let loading    = $state(true);
  let loadError  = $state<string | null>(null);
  let detailLoading = $state(false);
  let activeTab  = $state<'details' | 'vs_actual'>('details');

  let newExpCat      = $state('');
  let newExpAmount   = $state('');
  let newExpCurrency = $state(report.currency);

  // ── Derived ────────────────────────────────────────────────────────────────
  const selectedRow  = $derived(allRows.find(r => r.plan.id === selectedId) ?? null);
  const selectedPlan = $derived(selectedRow?.plan ?? null);
  const summary      = $derived(selectedRow?.summary ?? null);

  /** Currencies a plan can be in, all with two decimals */
  const PLAN_CURRENCIES = ['CAD', 'USD', 'EUR', 'GBP', 'AUD', 'CHF', 'SGD', 'INR'];

  /** Plan totals need a number, a missing rate counts as zero and shows as a blank equivalent */
  function toReport(minor: number, currency: string): number {
    return convert(minor, currency) ?? 0;
  }

  const overviewEarned = $derived(
    allRows
      .filter(r => r.plan.plan_type !== 'school')
      .reduce((s, r) => s + toReport(r.summary.net_savings_minor, r.plan.currency), 0)
  );
  const overviewSchool = $derived(
    allRows
      .filter(r => r.plan.plan_type === 'school')
      .reduce((s, r) => s + toReport(Math.abs(r.summary.net_savings_minor), r.plan.currency), 0)
  );
  const overviewNet = $derived(
    allRows.reduce((s, r) => s + toReport(r.summary.net_savings_minor, r.plan.currency), 0)
  );

  // weeks derived from dates (mirrors Rust logic)
  function planWeeks(plan: IncomePlan): number {
    if (plan.end_date) {
      const days = (new Date(plan.end_date).getTime() - new Date(plan.start_date).getTime()) / 86400000;
      if (days > 0) return days / 7;
    }
    return plan.total_weeks ?? 16;
  }

  // ── Formatting ─────────────────────────────────────────────────────────────
  function fmt(minor: number, currency = report.currency, cents = 0): string {
    return money(Math.abs(minor), currency, cents > 0);
  }
  function fmtRate(bps: number): string { return (bps / 100).toFixed(1) + '%'; }
  function fmtDollars(input: string): number {
    return Math.round(parseFloat(input.replace(/[^0-9.]/g, '')) * 100) || 0;
  }
  function fmtDate(d: string | null): string {
    if (!d) return '—';
    const [, m, day] = d.split('-');
    const months = ['Jan','Feb','Mar','Apr','May','Jun','Jul','Aug','Sep','Oct','Nov','Dec'];
    return `${months[parseInt(m) - 1]} ${parseInt(day)}`;
  }
  function fmtYear(d: string | null): string { return d ? d.slice(0, 4) : ''; }

  // ── Load ───────────────────────────────────────────────────────────────────
  async function loadAll() {
    loading = true; loadError = null;
    try {
      allRows = await getAllPlanSummaries();
    } catch (e) {
      loadError = String(e);
      console.error('[planning] loadAll:', e);
    } finally {
      loading = false;
    }
  }

  async function selectPlan(id: number) {
    selectedId = id;
    activeTab = 'details';
    detailLoading = true;
    try {
      [expenses, vsActual] = await Promise.all([getPlanExpenses(id), getPlanVsActual(id)]);
    } finally {
      detailLoading = false;
    }
  }

  async function reloadSummary() {
    if (!selectedId) return;
    const fresh = await getPlanSummary(selectedId);
    allRows = allRows.map(r => r.plan.id === selectedId ? { ...r, summary: fresh } : r);
  }

  // ── Mutations ──────────────────────────────────────────────────────────────
  async function newPlan() {
    const draft: IncomePlan = {
      id: 0, label: 'New Plan', employer: '',
      plan_type: 'internship', start_date: new Date().toISOString().slice(0, 7) + '-01',
      end_date: null, pay_type: 'hourly', rate_minor: 0, currency: 'USD',
      hours_per_week: 40, total_weeks: null, ot_hours_per_week: 0,
      housing_stipend_minor: 0, housing_stipend_taxable: false,
      federal_tax_bps: 2200, state_tax_bps: 700, fica_exempt: true,
      k401_bps: 0, tuition_minor: 0, fees_minor: 0,
    };
    const saved = await createOrUpdatePlan(draft);
    await loadAll();
    await selectPlan(saved.id);
  }

  async function savePlanField(field: keyof IncomePlan, value: unknown) {
    if (!selectedPlan) return;
    const updated = { ...selectedPlan, [field]: value } as IncomePlan;
    await createOrUpdatePlan(updated);
    await loadAll();
  }

  async function removePlan(id: number) {
    await deleteIncomePlan(id);
    await loadAll();
    if (selectedId === id) { selectedId = null; expenses = []; vsActual = []; }
  }

  async function saveExpense(exp: PlanExpense) {
    if (!selectedId) return;
    await upsertPlanExpense(selectedId, exp.category, exp.amount_per_month_minor, exp.currency);
    await reloadSummary();
  }

  async function removeExpense(category: string) {
    if (!selectedId) return;
    await deletePlanExpense(selectedId, category);
    expenses = expenses.filter(e => e.category !== category);
    await reloadSummary();
  }

  async function addExpense() {
    if (!newExpCat.trim() || !newExpAmount.trim() || !selectedId) return;
    await upsertPlanExpense(selectedId, newExpCat.trim(), fmtDollars(newExpAmount), newExpCurrency);
    expenses = await getPlanExpenses(selectedId);
    await reloadSummary();
    newExpCat = ''; newExpAmount = ''; newExpCurrency = report.currency;
  }

  onMount(async () => {
    getDbInfo().then(i => console.log('[planning] DB:', i)).catch(() => {});
    await loadAll();
  });
</script>

<div class="page">
  <header class="topbar">
    <div>
      <h1 class="page-title">Planning</h1>
      <p class="page-sub">Income plans · co-op · school terms</p>
    </div>
    <button class="btn-primary" onclick={newPlan}>+ New Plan</button>
  </header>

  <div class="content">
    {#if loading}
      <p class="muted">Loading…</p>
    {:else if loadError}
      <div class="error-state">
        <p class="error-msg">Failed to load plans: {loadError}</p>
        <button class="btn-secondary" onclick={loadAll}>Retry</button>
      </div>
    {:else if allRows.length === 0}
      <div class="empty-state">
        <p>No plans yet.</p>
        <button class="btn-primary" onclick={newPlan}>+ New Plan</button>
      </div>
    {:else}

      <!-- Overview bar -->
      <div class="overview-bar">
        <div class="ov-item">
          <span class="ov-label">Internship savings</span>
          <span class="ov-value pos">{fmt(Math.round(overviewEarned))}</span>
        </div>
        <div class="ov-sep"></div>
        <div class="ov-item">
          <span class="ov-label">School costs</span>
          <span class="ov-value neg">−{fmt(Math.round(overviewSchool))}</span>
        </div>
        <div class="ov-sep"></div>
        <div class="ov-item">
          <span class="ov-label">Net savings</span>
          <span class="ov-value" class:pos={overviewNet >= 0} class:neg={overviewNet < 0}>
            {overviewNet < 0 ? '−' : ''}{fmt(Math.abs(Math.round(overviewNet)))}
          </span>
        </div>
      </div>

      <!-- Plan list table -->
      <table class="plan-table">
        <thead>
          <tr>
            <th>Plan</th>
            <th>Dates</th>
            <th class="num">Weeks</th>
            <th class="num">Net savings / cost</th>
            <th class="num">In {report.currency}</th>
          </tr>
        </thead>
        <tbody>
          {#each allRows as row}
            {@const p = row.plan}
            {@const s = row.summary}
            {@const weeks = planWeeks(p)}
            {@const keyAmt = s.net_savings_minor}
            {@const isSelected = p.id === selectedId}
            <tr
              class="plan-row"
              class:selected={isSelected}
              onclick={() => selectPlan(p.id)}
            >
              <td>
                <span class="type-badge" class:intern={p.plan_type==='internship'} class:school={p.plan_type==='school'} class:fulltime={p.plan_type==='fulltime'}>
                  {p.plan_type === 'internship' ? 'INTERN' : p.plan_type === 'school' ? 'SCHOOL' : 'FT'}
                </span>
                <span class="plan-name">{p.label}</span>
                {#if p.employer}<span class="plan-employer">{p.employer}</span>{/if}
              </td>
              <td class="dates-cell">
                {fmtDate(p.start_date)} – {fmtDate(p.end_date)}
                <span class="year">{fmtYear(p.end_date ?? p.start_date)}</span>
              </td>
              <td class="num">{Math.round(weeks)}</td>
              <td class="num" class:pos={keyAmt >= 0} class:neg={keyAmt < 0}>
                {keyAmt < 0 ? '−' : ''}{fmt(Math.abs(keyAmt), p.currency)}
              </td>
              <td class="num muted">
                {p.currency !== report.currency ? fmt(Math.abs(Math.round(toReport(keyAmt, p.currency)))) : ''}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>

      <!-- Detail panel -->
      {#if selectedPlan && summary}
        <div class="detail-panel">
          <div class="detail-header">
            <input
              class="label-input"
              value={selectedPlan.label}
              onblur={(e) => savePlanField('label', (e.currentTarget as HTMLInputElement).value)}
            />
            <div class="detail-header-right">
              <label class="type-select-label">Type
                <select
                  value={selectedPlan.plan_type}
                  onchange={(e) => savePlanField('plan_type', (e.currentTarget as HTMLSelectElement).value)}
                >
                  <option value="internship">Internship</option>
                  <option value="school">School Term</option>
                  <option value="fulltime">Full-time</option>
                </select>
              </label>
              <button class="btn-danger" onclick={() => removePlan(selectedPlan.id)}>Delete</button>
            </div>
          </div>

          <div class="tab-bar">
            <button class="tab" class:on={activeTab==='details'} onclick={() => activeTab='details'}>Calculator</button>
            <button class="tab" class:on={activeTab==='vs_actual'} onclick={() => activeTab='vs_actual'} disabled={vsActual.length === 0}>
              vs Actual {vsActual.length > 0 ? `(${vsActual.length})` : ''}
            </button>
          </div>

          {#if activeTab === 'details'}
            <div class="calc-grid">

              <!-- OFFER / TERM DETAILS -->
              <section class="calc-section">
                <h3 class="section-title">
                  {selectedPlan.plan_type === 'school' ? 'Term Details' : 'Offer Details'}
                </h3>
                <table class="kv-table">
                  <tbody>
                  {#if selectedPlan.plan_type !== 'school'}
                  <tr>
                    <td>Employer</td>
                    <td><input class="kv-input" value={selectedPlan.employer}
                      onblur={(e) => savePlanField('employer', (e.currentTarget as HTMLInputElement).value)} /></td>
                  </tr>
                  {/if}
                  <tr>
                    <td>Currency</td>
                    <td>
                      <select class="kv-select" value={selectedPlan.currency}
                        onchange={(e) => savePlanField('currency', (e.currentTarget as HTMLSelectElement).value)}>
                        {#each PLAN_CURRENCIES as c}<option>{c}</option>{/each}
                      </select>
                    </td>
                  </tr>
                  <tr>
                    <td>Start Date</td>
                    <td><input class="kv-input" type="date" value={selectedPlan.start_date}
                      onblur={(e) => savePlanField('start_date', (e.currentTarget as HTMLInputElement).value)} /></td>
                  </tr>
                  <tr>
                    <td>End Date</td>
                    <td><input class="kv-input" type="date" value={selectedPlan.end_date ?? ''}
                      onblur={(e) => savePlanField('end_date', (e.currentTarget as HTMLInputElement).value || null)} /></td>
                  </tr>
                  <tr>
                    <td class="derived-label">Weeks (derived)</td>
                    <td class="derived-val">{Math.round(planWeeks(selectedPlan))} wks</td>
                  </tr>
                  {#if selectedPlan.plan_type !== 'school'}
                  <tr>
                    <td>{selectedPlan.pay_type === 'salary' ? 'Annual Salary' : 'Hourly Rate'}</td>
                    <td><input class="kv-input" value={(selectedPlan.rate_minor / 100).toFixed(2)}
                      onblur={(e) => savePlanField('rate_minor', fmtDollars((e.currentTarget as HTMLInputElement).value))} /></td>
                  </tr>
                  <tr>
                    <td>Hours / Week</td>
                    <td><input class="kv-input" type="number" value={selectedPlan.hours_per_week}
                      onblur={(e) => savePlanField('hours_per_week', parseFloat((e.currentTarget as HTMLInputElement).value) || 0)} /></td>
                  </tr>
                  <tr>
                    <td>OT Hours / Week</td>
                    <td><input class="kv-input" type="number" value={selectedPlan.ot_hours_per_week}
                      onblur={(e) => savePlanField('ot_hours_per_week', parseFloat((e.currentTarget as HTMLInputElement).value) || 0)} /></td>
                  </tr>
                  <tr>
                    <td>Housing Stipend / Month</td>
                    <td><input class="kv-input" value={(selectedPlan.housing_stipend_minor / 100).toFixed(2)}
                      onblur={(e) => savePlanField('housing_stipend_minor', fmtDollars((e.currentTarget as HTMLInputElement).value))} /></td>
                  </tr>
                  <tr>
                    <td>Stipend Taxable?</td>
                    <td>
                      <select class="kv-select" value={selectedPlan.housing_stipend_taxable ? '1' : '0'}
                        onchange={(e) => savePlanField('housing_stipend_taxable', (e.currentTarget as HTMLSelectElement).value === '1')}>
                        <option value="0">No</option><option value="1">Yes</option>
                      </select>
                    </td>
                  </tr>
                  {/if}
                  {#if selectedPlan.plan_type === 'school'}
                  <tr>
                    <td>Tuition</td>
                    <td><input class="kv-input" value={(selectedPlan.tuition_minor / 100).toFixed(2)}
                      onblur={(e) => savePlanField('tuition_minor', fmtDollars((e.currentTarget as HTMLInputElement).value))} /></td>
                  </tr>
                  <tr>
                    <td>Fees</td>
                    <td><input class="kv-input" value={(selectedPlan.fees_minor / 100).toFixed(2)}
                      onblur={(e) => savePlanField('fees_minor', fmtDollars((e.currentTarget as HTMLInputElement).value))} /></td>
                  </tr>
                  {/if}
                  </tbody>
                </table>
              </section>

              <!-- TAXES -->
              {#if selectedPlan.plan_type !== 'school'}
              <section class="calc-section">
                <h3 class="section-title">Taxes</h3>
                <table class="kv-table">
                  <tbody>
                  <tr>
                    <td>Federal Rate</td>
                    <td><input class="kv-input" value={(selectedPlan.federal_tax_bps / 100).toFixed(1)}
                      onblur={(e) => savePlanField('federal_tax_bps', Math.round(parseFloat((e.currentTarget as HTMLInputElement).value) * 100) || 0)} />%</td>
                  </tr>
                  <tr>
                    <td>State / Provincial</td>
                    <td><input class="kv-input" value={(selectedPlan.state_tax_bps / 100).toFixed(1)}
                      onblur={(e) => savePlanField('state_tax_bps', Math.round(parseFloat((e.currentTarget as HTMLInputElement).value) * 100) || 0)} />%</td>
                  </tr>
                  <tr>
                    <td>FICA Exempt</td>
                    <td>
                      <select class="kv-select" value={selectedPlan.fica_exempt ? '1' : '0'}
                        onchange={(e) => savePlanField('fica_exempt', (e.currentTarget as HTMLSelectElement).value === '1')}>
                        <option value="1">Yes</option><option value="0">No</option>
                      </select>
                    </td>
                  </tr>
                  <tr>
                    <td>401k / RRSP</td>
                    <td><input class="kv-input" value={(selectedPlan.k401_bps / 100).toFixed(1)}
                      onblur={(e) => savePlanField('k401_bps', Math.round(parseFloat((e.currentTarget as HTMLInputElement).value) * 100) || 0)} />%</td>
                  </tr>
                  </tbody>
                </table>
              </section>
              {/if}

              <!-- INCOME BREAKDOWN -->
              {#if selectedPlan.plan_type !== 'school'}
              <section class="calc-section">
                <h3 class="section-title">Income {detailLoading ? '…' : ''}</h3>
                <table class="kv-table readonly">
                  <tbody>
                  <tr><td>Base Pay</td>              <td class="amt">{fmt(summary.base_pay_minor, selectedPlan.currency)}</td></tr>
                  <tr><td>Overtime (1.5×)</td>       <td class="amt">{fmt(summary.ot_pay_minor, selectedPlan.currency)}</td></tr>
                  <tr><td>Housing Stipend</td>        <td class="amt">{fmt(summary.housing_stipend_minor, selectedPlan.currency)}</td></tr>
                  <tr class="subtotal"><td>Gross (excl. stipend)</td><td class="amt">{fmt(summary.gross_excl_stipend_minor, selectedPlan.currency)}</td></tr>
                  <tr class="subtotal"><td>Total Gross</td>          <td class="amt">{fmt(summary.total_gross_minor, selectedPlan.currency)}</td></tr>
                  </tbody>
                </table>
              </section>

              <section class="calc-section">
                <h3 class="section-title">After Tax {detailLoading ? '…' : ''}</h3>
                <table class="kv-table readonly">
                  <tbody>
                  <tr><td>Federal ({fmtRate(selectedPlan.federal_tax_bps)})</td>  <td class="amt neg">−{fmt(summary.federal_tax_minor, selectedPlan.currency)}</td></tr>
                  <tr><td>State ({fmtRate(selectedPlan.state_tax_bps)})</td>       <td class="amt neg">−{fmt(summary.state_tax_minor, selectedPlan.currency)}</td></tr>
                  {#if !selectedPlan.fica_exempt}<tr><td>FICA (7.65%)</td>                 <td class="amt neg">−{fmt(summary.fica_tax_minor, selectedPlan.currency)}</td></tr>{/if}
                  <tr><td>401k ({fmtRate(selectedPlan.k401_bps)})</td>            <td class="amt neg">−{fmt(summary.k401_deduction_minor, selectedPlan.currency)}</td></tr>
                  <tr class="highlight-row"><td>Net Take-Home</td>                 <td class="amt pos">{fmt(summary.net_takehome_minor, selectedPlan.currency)}</td></tr>
                  </tbody>
                </table>
                {#if selectedPlan.currency !== report.currency}
                  <p class="cad-equiv">≈ {fmt(Math.round(toReport(summary.net_takehome_minor, selectedPlan.currency)))}</p>
                {/if}
              </section>
              {/if}

              <!-- SCHOOL TUITION -->
              {#if selectedPlan.plan_type === 'school'}
              <section class="calc-section">
                <h3 class="section-title">Tuition &amp; Fees {detailLoading ? '…' : ''}</h3>
                <table class="kv-table readonly">
                  <tbody>
                  <tr><td>Tuition</td>  <td class="amt neg">−{fmt(selectedPlan.tuition_minor, selectedPlan.currency)}</td></tr>
                  <tr><td>Fees</td>     <td class="amt neg">−{fmt(selectedPlan.fees_minor, selectedPlan.currency)}</td></tr>
                  <tr class="subtotal"><td>Total</td><td class="amt neg">−{fmt(summary.tuition_and_fees_minor, selectedPlan.currency)}</td></tr>
                  </tbody>
                </table>
              </section>
              {/if}

              <!-- MONTHLY EXPENSES -->
              <section class="calc-section expenses-section">
                <h3 class="section-title">Monthly Expenses {detailLoading ? '…' : ''}</h3>
                <table class="kv-table">
                  <thead>
                    <tr><th>Category</th><th class="amt">$/month</th><th class="amt">Term total</th><th></th></tr>
                  </thead>
                  <tbody>
                    {#each expenses as exp (exp.category)}
                      {@const termTotal = exp.amount_per_month_minor * planWeeks(selectedPlan) / 4}
                      <tr>
                        <td>{exp.category}</td>
                        <td class="amt">
                          <input class="kv-input amt-input"
                            value={(exp.amount_per_month_minor / 100).toFixed(0)}
                            onblur={(e) => {
                              exp.amount_per_month_minor = Math.round(parseFloat((e.currentTarget as HTMLInputElement).value) * 100) || 0;
                              saveExpense(exp);
                            }}
                          />
                        </td>
                        <td class="amt muted">{fmt(Math.round(termTotal), exp.currency)}</td>
                        <td><button class="btn-icon" onclick={() => removeExpense(exp.category)}>✕</button></td>
                      </tr>
                    {/each}
                    <tr class="add-row">
                      <td><input class="kv-input" placeholder="Category" bind:value={newExpCat} /></td>
                      <td><input class="kv-input amt-input" placeholder="0" bind:value={newExpAmount} /></td>
                      <td>
                        <select class="kv-select" bind:value={newExpCurrency}>
                          {#each PLAN_CURRENCIES as c}<option>{c}</option>{/each}
                        </select>
                      </td>
                      <td><button class="btn-icon add" onclick={addExpense}>+</button></td>
                    </tr>
                    {#if expenses.length > 0}
                    <tr class="subtotal">
                      <td>Total</td>
                      <td class="amt">{fmt(Math.round(summary.total_expenses_minor / (planWeeks(selectedPlan) / 4)), selectedPlan.currency)}/mo</td>
                      <td class="amt">{fmt(summary.total_expenses_minor, selectedPlan.currency)}</td>
                      <td></td>
                    </tr>
                    {/if}
                  </tbody>
                </table>
              </section>

              <!-- BOTTOM LINE -->
              <section class="calc-section summary-section">
                <h3 class="section-title">Summary</h3>
                <div class="summary-box" class:neg={summary.net_savings_minor < 0} class:pos={summary.net_savings_minor >= 0}>
                  <span class="summary-label">{summary.net_savings_minor >= 0 ? 'NET SAVINGS' : 'NET COST'}</span>
                  <span class="summary-big">{summary.net_savings_minor < 0 ? '−' : ''}{fmt(Math.abs(summary.net_savings_minor), selectedPlan.currency)}</span>
                  {#if selectedPlan.currency !== report.currency}
                    <span class="summary-cad">≈ {fmt(Math.abs(Math.round(toReport(summary.net_savings_minor, selectedPlan.currency))))}</span>
                  {/if}
                </div>
                <div class="summary-row">
                  <div class="summary-stat">
                    <span class="stat-label">Per Week</span>
                    <span class="stat-val">{fmt(Math.abs(summary.savings_per_week_minor), selectedPlan.currency)}</span>
                  </div>
                  <div class="summary-stat">
                    <span class="stat-label">Per Month</span>
                    <span class="stat-val">{fmt(Math.abs(summary.savings_per_month_minor), selectedPlan.currency)}</span>
                  </div>
                  {#if selectedPlan.plan_type !== 'school'}
                  <div class="summary-stat">
                    <span class="stat-label">Net Take-Home</span>
                    <span class="stat-val">{fmt(summary.net_takehome_minor, selectedPlan.currency)}</span>
                  </div>
                  {/if}
                  <div class="summary-stat">
                    <span class="stat-label">Total Expenses</span>
                    <span class="stat-val">{fmt(summary.total_expenses_minor, selectedPlan.currency)}</span>
                  </div>
                </div>
              </section>

            </div><!-- calc-grid -->

          {:else if activeTab === 'vs_actual'}
            <div class="vs-section">
              <p class="vs-note">
                Comparing {vsActual[0]?.months_elapsed.toFixed(1) ?? '?'} months of actual spending
                in {selectedPlan.start_date} → today vs your monthly plan.
              </p>
              <table class="vs-table">
                <thead>
                  <tr>
                    <th>Category</th>
                    <th class="amt">Planned / mo</th>
                    <th class="amt">Actual / mo ({report.currency})</th>
                    <th class="amt">Diff</th>
                  </tr>
                </thead>
                <tbody>
                  {#each vsActual as row}
                    {@const plannedReport = Math.round(toReport(row.planned_per_month_minor, row.planned_currency))}
                    {@const diff = row.actual_per_month_report_minor - plannedReport}
                    <tr>
                      <td>{row.category}</td>
                      <td class="amt">{fmt(row.planned_per_month_minor, row.planned_currency)}</td>
                      <td class="amt">{fmt(row.actual_per_month_report_minor)}</td>
                      <td class="amt" class:pos={diff <= 0} class:neg={diff > 0}>
                        {diff > 0 ? '−' : '+'}{fmt(Math.abs(diff))}
                      </td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          {/if}

        </div><!-- detail-panel -->
      {/if}

    {/if}
  </div>
</div>

<style>
  .page { display: flex; flex-direction: column; height: 100%; overflow: hidden; }

  .topbar {
    padding: 20px 28px;
    background: var(--surface);
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
    display: flex; align-items: flex-start; justify-content: space-between;
  }
  .page-title { font-size: 20px; font-weight: 700; }
  .page-sub { font-size: 12px; color: var(--text-3); margin-top: 1px; }

  .content {
    flex: 1; overflow-y: auto; padding: 24px 28px;
    display: flex; flex-direction: column; gap: 20px;
  }

  .empty-state { text-align: center; padding: 60px 20px; color: var(--text-3); display: flex; flex-direction: column; align-items: center; gap: 16px; }
  .error-state { padding: 20px; }
  .error-msg { color: var(--neg, #d44); font-size: 13px; margin-bottom: 10px; }

  /* ── Overview bar ── */
  .overview-bar {
    display: flex; align-items: center; gap: 0;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--r);
    padding: 18px 28px;
  }
  .ov-item { display: flex; flex-direction: column; gap: 4px; flex: 1; }
  .ov-sep { width: 1px; height: 36px; background: var(--border); margin: 0 28px; }
  .ov-label { font-size: 11px; color: var(--text-3); text-transform: uppercase; letter-spacing: 0.6px; font-weight: 600; }
  .ov-value { font-size: 22px; font-weight: 700; }
  .ov-value.pos { color: var(--pos, #2a9d4e); }
  .ov-value.neg { color: var(--neg, #d44); }

  /* ── Plan table ── */
  .plan-table {
    width: 100%; border-collapse: collapse;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--r);
    overflow: hidden;
    font-size: 13px;
  }
  .plan-table th {
    padding: 10px 14px; text-align: left;
    font-size: 11px; font-weight: 600; color: var(--text-3);
    text-transform: uppercase; letter-spacing: 0.5px;
    border-bottom: 1px solid var(--border);
    background: var(--bg);
  }
  .plan-table th.num, .plan-table td.num { text-align: right; }
  .plan-row {
    cursor: pointer;
    border-bottom: 1px solid var(--border);
    transition: background 0.1s;
  }
  .plan-row:last-child { border-bottom: none; }
  .plan-row:hover { background: color-mix(in srgb, var(--accent) 4%, transparent); }
  .plan-row.selected { background: color-mix(in srgb, var(--accent) 8%, transparent); }
  .plan-row td { padding: 12px 14px; vertical-align: middle; }

  .type-badge {
    font-size: 10px; font-weight: 700; letter-spacing: 0.8px;
    padding: 2px 5px; border-radius: 3px; text-transform: uppercase;
    margin-right: 8px; vertical-align: middle;
  }
  .type-badge.intern  { background: color-mix(in srgb, var(--accent) 15%, transparent); color: var(--accent); }
  .type-badge.school  { background: color-mix(in srgb, #8b5cf6 15%, transparent); color: #8b5cf6; }
  .type-badge.fulltime{ background: color-mix(in srgb, var(--pos, #2a9d4e) 15%, transparent); color: var(--pos, #2a9d4e); }

  .plan-name { font-weight: 600; }
  .plan-employer { font-size: 11px; color: var(--text-3); margin-left: 6px; }
  .dates-cell { font-size: 12px; color: var(--text-2); }
  .year { font-size: 11px; color: var(--text-3); margin-left: 4px; }
  .pos { color: var(--pos, #2a9d4e); }
  .neg { color: var(--neg, #d44); }
  .muted { color: var(--text-3); }

  /* ── Detail panel ── */
  .detail-panel {
    background: var(--surface);
    border-radius: var(--r);
    border: 1px solid var(--border);
    box-shadow: var(--shadow);
    padding: 24px;
    display: flex; flex-direction: column; gap: 20px;
  }

  .detail-header { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
  .detail-header-right { display: flex; align-items: center; gap: 12px; }

  .label-input {
    font-size: 18px; font-weight: 700;
    background: transparent; border: none; border-bottom: 1px solid transparent;
    color: var(--text-1); padding: 2px 0; width: 280px;
  }
  .label-input:hover, .label-input:focus { border-bottom-color: var(--accent); outline: none; }
  .type-select-label { font-size: 12px; color: var(--text-3); display: flex; align-items: center; gap: 6px; }

  /* ── Tabs ── */
  .tab-bar { display: flex; gap: 2px; border-bottom: 1px solid var(--border); }
  .tab {
    padding: 8px 16px; font-size: 13px; font-weight: 500;
    background: none; border: none; border-bottom: 2px solid transparent;
    cursor: pointer; color: var(--text-3); margin-bottom: -1px;
  }
  .tab.on { color: var(--accent); border-bottom-color: var(--accent); }
  .tab:disabled { opacity: 0.4; cursor: default; }

  /* ── Calculator grid ── */
  .calc-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
    gap: 20px;
  }
  .expenses-section { grid-column: 1 / -1; }
  .summary-section  { grid-column: 1 / -1; }

  .calc-section { display: flex; flex-direction: column; gap: 10px; }
  .section-title { font-size: 11px; font-weight: 700; text-transform: uppercase; letter-spacing: 0.7px; color: var(--text-3); }

  .kv-table { width: 100%; border-collapse: collapse; font-size: 13px; }
  .kv-table td { padding: 5px 0; vertical-align: middle; }
  .kv-table td:first-child { color: var(--text-2); padding-right: 12px; white-space: nowrap; }
  .kv-table th { font-size: 11px; color: var(--text-3); font-weight: 600; padding: 4px 0; text-align: left; }
  .kv-table th.amt, .kv-table td.amt { text-align: right; }
  .kv-table.readonly td:first-child { color: var(--text-3); }
  .kv-table tr.subtotal td { border-top: 1px solid var(--border); font-weight: 600; padding-top: 7px; }
  .kv-table tr.highlight-row td { font-weight: 700; font-size: 14px; color: var(--text-1); }

  .derived-label { color: var(--text-3) !important; font-style: italic; font-size: 12px; }
  .derived-val { color: var(--text-3) !important; font-size: 12px; }

  .kv-input {
    background: transparent; border: none; border-bottom: 1px solid transparent;
    color: var(--text-1); font-size: 13px; padding: 1px 2px; width: 100%; text-align: right;
    font-family: inherit;
  }
  .kv-input:hover, .kv-input:focus { border-bottom-color: var(--accent); outline: none; }
  .kv-select {
    background: var(--bg); border: 1px solid var(--border); border-radius: 4px;
    color: var(--text-1); font-size: 12px; padding: 2px 4px;
  }
  .amt-input { width: 70px; }
  .amt { text-align: right; }
  .neg { color: var(--neg, #d44); }
  .pos { color: var(--pos, #2a9d4e); }
  .cad-equiv { font-size: 12px; color: var(--text-3); text-align: right; margin-top: 4px; }

  /* ── Expenses add row ── */
  .add-row td { padding-top: 10px; }
  .btn-icon {
    background: none; border: 1px solid var(--border); border-radius: 4px;
    padding: 2px 6px; cursor: pointer; font-size: 12px; color: var(--text-3);
  }
  .btn-icon:hover { border-color: var(--accent); color: var(--accent); }
  .btn-icon.add { border-color: var(--accent); color: var(--accent); font-weight: 700; }

  /* ── Summary box ── */
  .summary-box {
    padding: 20px 24px; border-radius: var(--r);
    display: flex; flex-direction: column; gap: 4px;
    background: color-mix(in srgb, var(--accent) 6%, var(--bg));
    border: 1px solid color-mix(in srgb, var(--accent) 25%, transparent);
  }
  .summary-box.neg {
    background: color-mix(in srgb, var(--neg, #d44) 6%, var(--bg));
    border-color: color-mix(in srgb, var(--neg, #d44) 20%, transparent);
  }
  .summary-label { font-size: 10px; font-weight: 700; letter-spacing: 1px; text-transform: uppercase; color: var(--text-3); }
  .summary-big { font-size: 32px; font-weight: 800; }
  .summary-box.pos .summary-big { color: var(--pos, #2a9d4e); }
  .summary-box.neg .summary-big { color: var(--neg, #d44); }
  .summary-cad { font-size: 13px; color: var(--text-3); }

  .summary-row { display: flex; gap: 24px; flex-wrap: wrap; margin-top: 8px; }
  .summary-stat { display: flex; flex-direction: column; gap: 2px; }
  .stat-label { font-size: 11px; color: var(--text-3); }
  .stat-val { font-size: 14px; font-weight: 600; }

  /* ── vs Actual ── */
  .vs-section { display: flex; flex-direction: column; gap: 12px; }
  .vs-note { font-size: 12px; color: var(--text-3); }
  .vs-table { width: 100%; border-collapse: collapse; font-size: 13px; }
  .vs-table th { padding: 6px 10px; font-size: 11px; font-weight: 600; color: var(--text-3); text-align: left; border-bottom: 1px solid var(--border); }
  .vs-table td { padding: 8px 10px; border-bottom: 1px solid color-mix(in srgb, var(--border) 50%, transparent); }
  .vs-table th.amt, .vs-table td.amt { text-align: right; }

  /* ── Global buttons (duplicated here for self-containment) ── */
  .btn-primary {
    background: var(--accent); color: #fff; border: none;
    padding: 8px 16px; border-radius: var(--r); cursor: pointer; font-size: 13px; font-weight: 600;
  }
  .btn-secondary {
    background: var(--surface); color: var(--text-1); border: 1px solid var(--border);
    padding: 8px 16px; border-radius: var(--r); cursor: pointer; font-size: 13px;
  }
  .btn-danger {
    background: none; color: var(--neg, #d44); border: 1px solid color-mix(in srgb, var(--neg, #d44) 40%, transparent);
    padding: 6px 12px; border-radius: var(--r); cursor: pointer; font-size: 12px;
  }
</style>
