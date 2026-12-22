<script lang="ts">
  import '../app.css';
  import { page } from '$app/stores';
  import { onMount } from 'svelte';
  import { getAlertCount } from '$lib/api';
  import { loadReport } from '$lib/money.svelte.js';

  let { children } = $props();

  let theme = $state<'light' | 'dark'>('dark');
  let unread = $state(0);

  async function refreshUnread() {
    try { unread = await getAlertCount(); } catch { unread = 0; }
  }

  /* Recount on every navigation, and when the inbox says it changed */
  $effect(() => {
    void $page.url.pathname;
    refreshUnread();
  });

  onMount(() => {
    loadReport().catch(() => {});
    window.addEventListener('alerts-changed', refreshUnread);
    const saved = (localStorage.getItem('fd-theme') as 'light' | 'dark') ?? 'dark';
    theme = saved;
    document.documentElement.setAttribute('data-theme', saved);
    return () => window.removeEventListener('alerts-changed', refreshUnread);
  });

  function toggleTheme() {
    theme = theme === 'dark' ? 'light' : 'dark';
    document.documentElement.setAttribute('data-theme', theme);
    localStorage.setItem('fd-theme', theme);
  }

  const links = [
    { href: '/',             label: 'Overview',      icon: '⊞' },
    { href: '/spending',     label: 'Spending',      icon: '◎' },
    { href: '/transactions', label: 'Transactions',  icon: '≡' },
    { href: '/insights',     label: 'Insights',      icon: '◈' },
    { href: '/analysis',     label: 'Analysis',      icon: '∿' },
    { href: '/planning',     label: 'Planning',      icon: '↗' },
    { href: '/alerts',       label: 'Inbox',         icon: '⚑' },
    { href: '/setup',        label: 'Setup',         icon: '+' },
  ];

  function active(href: string) {
    if (href === '/') return $page.url.pathname === '/';
    return $page.url.pathname.startsWith(href);
  }
</script>

<div class="shell">
  <nav class="sidebar">

    <div class="brand">
      <span class="brand-gem">
        <!-- Rising bar chart — solid fills render crisply at small sizes -->
        <svg width="20" height="18" viewBox="0 0 20 18" fill="currentColor" xmlns="http://www.w3.org/2000/svg">
          <rect x="0"  y="12" width="5" height="6" rx="1.5"/>
          <rect x="7"  y="7"  width="5" height="11" rx="1.5"/>
          <rect x="14" y="2"  width="5" height="16" rx="1.5"/>
          <rect x="0"  y="0"  width="20" height="1.5" rx="0.75" opacity="0.3"/>
        </svg>
      </span>
      <div class="brand-name">
        <span class="brand-top">Financial</span>
        <span class="brand-sub">Dashboard</span>
      </div>
    </div>

    <div class="nav-links">
      {#each links as link}
        <a href={link.href} class="nav-link" class:active={active(link.href)}>
          <span class="nav-icon">{link.icon}</span>
          <span>{link.label}</span>
          {#if link.href === '/alerts' && unread > 0}<span class="nav-badge">{unread}</span>{/if}
        </a>
      {/each}
    </div>

    <div class="sidebar-footer">
      <button class="theme-btn" onclick={toggleTheme} title="Toggle {theme === 'dark' ? 'light' : 'dark'} mode">
        {#if theme === 'dark'}
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="12" cy="12" r="5"/><line x1="12" y1="1" x2="12" y2="3"/><line x1="12" y1="21" x2="12" y2="23"/>
            <line x1="4.22" y1="4.22" x2="5.64" y2="5.64"/><line x1="18.36" y1="18.36" x2="19.78" y2="19.78"/>
            <line x1="1" y1="12" x2="3" y2="12"/><line x1="21" y1="12" x2="23" y2="12"/>
            <line x1="4.22" y1="19.78" x2="5.64" y2="18.36"/><line x1="18.36" y1="5.64" x2="19.78" y2="4.22"/>
          </svg>
        {:else}
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/>
          </svg>
        {/if}
      </button>
      <span class="db-label">data/fin.db</span>
    </div>

  </nav>

  <div class="main">
    {@render children()}
  </div>
</div>

<style>
  .shell { display: flex; height: 100vh; overflow: hidden; }

  /* ── Sidebar ─────────────────────────────────────────────────────────────── */
  .sidebar {
    width: 212px;
    flex-shrink: 0;
    background: var(--sidebar);
    display: flex;
    flex-direction: column;
    border-right: 1px solid rgba(255,255,255,0.045);
  }

  /* Brand */
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 22px 18px 20px;
    border-bottom: 1px solid rgba(255,255,255,0.05);
  }
  .brand-gem {
    color: var(--accent);
    flex-shrink: 0;
    display: flex;
    align-items: center;
  }
  .brand-name {
    display: flex;
    flex-direction: column;
    line-height: 1.2;
  }
  .brand-top {
    color: var(--sidebar-t);
    font-size: 13px;
    font-weight: 700;
    letter-spacing: 0.01em;
  }
  .brand-sub {
    color: var(--sidebar-m);
    font-size: 10.5px;
    font-weight: 400;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }

  /* Nav */
  .nav-links {
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding: 12px 10px;
    flex: 1;
  }
  .nav-link {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 8px 10px;
    border-radius: var(--r-sm);
    color: var(--sidebar-m);
    font-size: 13px;
    font-weight: 500;
    letter-spacing: 0.005em;
    transition: color 0.1s, background 0.1s;
  }
  .nav-link:hover {
    color: var(--sidebar-t);
    background: var(--sidebar-2);
  }
  .nav-link.active {
    color: var(--sidebar-t);
    background: var(--sidebar-active);
    border-left: 2px solid var(--accent);
    padding-left: 8px;
  }
  .nav-icon {
    font-size: 13px;
    width: 17px;
    text-align: center;
    flex-shrink: 0;
    opacity: 0.75;
  }
  .nav-link.active .nav-icon { opacity: 1; }
  .nav-badge { margin-left: auto; background: var(--accent); color: var(--sidebar); font-size: 10px; font-weight: 700; border-radius: 9px; padding: 1px 6px; }

  /* Footer */
  .sidebar-footer {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 14px 14px;
    border-top: 1px solid rgba(255,255,255,0.05);
  }
  .theme-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border-radius: 6px;
    background: var(--sidebar-2);
    border: 1px solid rgba(255,255,255,0.12);
    color: var(--accent);
    flex-shrink: 0;
    transition: color 0.1s, background 0.1s, border-color 0.1s;
  }
  .theme-btn:hover {
    color: var(--sidebar-t);
    background: var(--sidebar-active);
    border-color: rgba(255,255,255,0.2);
  }
  .db-label {
    font-family: 'JetBrains Mono', monospace;
    font-size: 9.5px;
    color: var(--sidebar-m);
    opacity: 0.5;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    letter-spacing: 0;
  }

  /* ── Main content ─────────────────────────────────────────────────────────── */
  .main { flex: 1; overflow: hidden; display: flex; flex-direction: column; }
</style>
