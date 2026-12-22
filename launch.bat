@echo off
set "EXE=%~dp0target\release\fin-desktop.exe"

if exist "%EXE%" (
    start "" "%EXE%"
    exit /b 0
)

echo.
echo  No release build found.
echo  Build it once with:
echo.
echo    cd apps\desktop
echo    npm run tauri build
echo.
echo  After that, double-clicking launch.bat will open the app instantly.
echo.
pause
