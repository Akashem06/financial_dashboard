# fin-menu.ps1 — interactive launcher for the fin CLI
# Double-click fin-menu.bat to run this.

$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $Root

# Find the fin.exe binary (release preferred, fall back to debug)
$FinExe = $null
foreach ($candidate in @("target\release\fin.exe", "target\debug\fin.exe")) {
    if (Test-Path (Join-Path $Root $candidate)) {
        $FinExe = Join-Path $Root $candidate
        break
    }
}

if (-not $FinExe) {
    Write-Host ""
    Write-Host "  fin.exe not found. Build it first:" -ForegroundColor Yellow
    Write-Host "    cargo build -p cli" -ForegroundColor Cyan
    Write-Host ""
    Read-Host "  Press Enter to exit"
    exit
}

function Run-Fin {
    param([string[]]$Args)
    & $FinExe @Args
    Write-Host ""
}

function Show-Header {
    Clear-Host
    Write-Host ""
    Write-Host "  ══════════════════════════════════════════" -ForegroundColor DarkGray
    Write-Host "   fin  ·  personal finance ledger" -ForegroundColor White
    Write-Host "  ══════════════════════════════════════════" -ForegroundColor DarkGray
    Write-Host ""
}

function Show-Menu {
    Write-Host "   SYNC & IMPORT" -ForegroundColor DarkGray
    Write-Host "    1  Sync Wise"
    Write-Host "    2  Import a CSV file"
    Write-Host ""
    Write-Host "   REPORTS" -ForegroundColor DarkGray
    Write-Host "    3  Spending  (this month)"
    Write-Host "    4  Spending  (pick a month)"
    Write-Host "    5  Net worth"
    Write-Host "    6  Top merchants  (this month)"
    Write-Host ""
    Write-Host "   MAINTENANCE" -ForegroundColor DarkGray
    Write-Host "    7  Categorize transactions"
    Write-Host "    8  Categorize  (interactive — review one by one)"
    Write-Host "    9  Set account balance  (manual snapshot)"
    Write-Host "   10  Refresh FX rates"
    Write-Host "   11  List accounts"
    Write-Host "   12  Plaid sync  (run once from Canada first)"
    Write-Host ""
    Write-Host "    0  Exit"
    Write-Host ""
}

while ($true) {
    Show-Header
    Show-Menu

    $choice = Read-Host "  → "

    Show-Header

    switch ($choice.Trim()) {

        "1" {
            Write-Host "  Syncing Wise…" -ForegroundColor Cyan
            Write-Host ""
            Run-Fin "wise-sync"
            Read-Host "  Press Enter to continue"
        }

        "2" {
            Write-Host "  Drag the CSV file into this window and press Enter," -ForegroundColor Cyan
            Write-Host "  or type the full path:" -ForegroundColor Cyan
            Write-Host ""
            $path = (Read-Host "  File path").Trim().Trim('"')
            if (-not (Test-Path $path)) {
                Write-Host "  File not found." -ForegroundColor Red
                Read-Host "  Press Enter to continue"
                continue
            }
            Write-Host ""
            Run-Fin "accounts", "list"
            $account = Read-Host "  Account name (copy exactly from the list above)"
            Write-Host ""
            Run-Fin "import", $path, "--account", $account
            Read-Host "  Press Enter to continue"
        }

        "3" {
            Run-Fin "report", "spending"
            Read-Host "  Press Enter to continue"
        }

        "4" {
            $month = Read-Host "  Month (YYYY-MM)"
            Write-Host ""
            Run-Fin "report", "spending", "--month", $month.Trim()
            Read-Host "  Press Enter to continue"
        }

        "5" {
            Run-Fin "report", "networth"
            Read-Host "  Press Enter to continue"
        }

        "6" {
            Run-Fin "report", "merchants"
            Read-Host "  Press Enter to continue"
        }

        "7" {
            Write-Host "  Running auto-categorization rules…" -ForegroundColor Cyan
            Write-Host ""
            Run-Fin "categorize"
            Read-Host "  Press Enter to continue"
        }

        "8" {
            Write-Host "  Interactive categorization — type a number to assign, s to skip, q to quit." -ForegroundColor Cyan
            Write-Host ""
            Run-Fin "categorize", "--interactive"
            Read-Host "  Press Enter to continue"
        }

        "9" {
            Write-Host ""
            Run-Fin "accounts", "list"
            $account = Read-Host "  Account name"
            $amount  = Read-Host "  Balance (e.g. 12345.67 or -10000.00)"
            $date    = Read-Host "  Date (YYYY-MM-DD, or press Enter for today)"
            if ([string]::IsNullOrWhiteSpace($date)) {
                $date = (Get-Date).ToString("yyyy-MM-dd")
            }
            Write-Host ""
            Run-Fin "balance", $account.Trim(), "--amount", $amount.Trim(), "--date", $date.Trim()
            Read-Host "  Press Enter to continue"
        }

        "10" {
            Write-Host "  Fetching FX rates from Bank of Canada…" -ForegroundColor Cyan
            Write-Host ""
            Run-Fin "fx-fetch"
            Read-Host "  Press Enter to continue"
        }

        "11" {
            Run-Fin "accounts", "list"
            Read-Host "  Press Enter to continue"
        }

        "12" {
            Write-Host "  Plaid sync (needs an active linked account — run from Canada first)" -ForegroundColor Yellow
            Write-Host ""
            Run-Fin "plaid", "sync"
            Read-Host "  Press Enter to continue"
        }

        "0" { exit }

        default {
            Write-Host "  Unknown option." -ForegroundColor Red
            Start-Sleep -Milliseconds 800
        }
    }
}
