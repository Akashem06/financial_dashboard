<!--
  @file   Categories.svelte
  @brief  Rename, nest and merge categories, and set standing budgets
  @date   2026-12-19
  @author Aryan Kashem
-->
<script lang="ts">
  import { addCategory, renameCategory, setCategoryParent, mergeCategory, setBudget } from '$lib/api.js';
  import { decimal, report } from '$lib/money.svelte.js';
  import type { Budget, Category } from '$lib/types.js';

  let { categories, budgets, reload }: {
    categories: Category[]; budgets: Budget[]; reload: () => Promise<void>;
  } = $props();

  let name = $state('');
  let kind = $state('expense');
  let from = $state('');
  let into = $state('');
  let sure = $state(false);
  let error = $state('');

  const budgetOf = (c: Category) => budgets.find(b => b.category === c.name);
  const parents = (c: Category) =>
    categories.filter(p => p.kind === c.kind && !p.parent && p.id !== c.id);
  const hasChildren = (c: Category) => categories.some(x => x.parent === c.name);
  const source = $derived(categories.find(c => c.name === from));

  async function run(f: () => Promise<unknown>) {
    error = '';
    try { await f(); } catch (e) { error = String(e); }
    /* Reload after a failure too, so a refused edit snaps back */
    await reload();
  }

  function rename(c: Category, input: HTMLInputElement) {
    const to = input.value.trim();
    if (to && to !== c.name) run(() => renameCategory(c.name, to)).then(() => (input.value = c.name));
    else input.value = c.name;
  }

  function saveBudget(c: Category, value: string) {
    const b = budgetOf(c);
    const cur = b?.currency ?? report.currency;
    if (value.trim() !== (b ? decimal(b.amount_minor, cur) : '')) run(() => setBudget(c.name, value, cur));
  }

  async function merge() {
    if (!sure) { sure = true; return; }
    await run(() => mergeCategory(from, into));
    from = into = ''; sure = false;
  }
</script>

<section class="card">
  <h2>Categories and budgets</h2>
  <p class="hint">A monthly budget here applies whenever your current plan does not set one. A parent's budget covers everything nested under it.</p>

  <div class="scroll"><table>
    <thead><tr><th>Name</th><th>Kind</th><th>Nested under</th><th class="num">Transactions</th><th>Monthly budget</th></tr></thead>
    <tbody>
      {#each categories as c (c.id)}
        <tr>
          <td>{#if c.protected}{c.name}{:else}<input aria-label="Name of {c.name}" value={c.name} onblur={(e) => rename(c, e.currentTarget)} />{/if}</td>
          <td>{c.kind}</td>
          <td>
            <select aria-label="Parent of {c.name}" value={c.parent ?? ''} disabled={hasChildren(c)}
              onchange={(e) => run(() => setCategoryParent(c.name, e.currentTarget.value || null))}>
              <option value="">None</option>
              {#each parents(c) as p}<option>{p.name}</option>{/each}
            </select>
          </td>
          <td class="num">{c.tx_count}</td>
          <td>{#if c.kind === 'expense'}{@const b = budgetOf(c)}
            <input class="amt" aria-label="Monthly budget for {c.name}" placeholder="none"
              value={b ? decimal(b.amount_minor, b.currency) : ''} onblur={(e) => saveBudget(c, e.currentTarget.value)} />
            <span class="muted">{b?.currency ?? report.currency}</span>{/if}</td>
        </tr>
      {/each}
    </tbody>
  </table></div>

  <div class="row divide">
    <label>New category <input bind:value={name} /></label>
    <label>Kind <select bind:value={kind}><option>expense</option><option>income</option><option>transfer</option></select></label>
    <button class="btn" disabled={!name.trim()} onclick={() => run(() => addCategory(name, kind)).then(() => (name = ''))}>Add category</button>
  </div>
  <div class="row divide">
    <label>Merge <select bind:value={from} onchange={() => { into = ''; sure = false; }}>
      <option value="">Choose</option>{#each categories.filter(c => !c.protected) as c}<option>{c.name}</option>{/each}</select></label>
    <label>into <select bind:value={into} onchange={() => (sure = false)}>
      <option value="">Choose</option>{#each categories.filter(c => c.kind === source?.kind && c.name !== from) as c}<option>{c.name}</option>{/each}</select></label>
    <button class="btn" disabled={!from || !into} onclick={merge}>
      {sure ? `Move ${source?.tx_count ?? 0} transactions and delete ${from}` : 'Merge'}</button>
  </div>
  {#if error}<p class="err">{error}</p>{/if}
</section>

<style>
  .amt { width: 90px; text-align: right; }
</style>
