@echo off
rem Runs the app from source in development mode (no installer build).
rem Frontend changes reload instantly; Rust changes trigger an automatic rebuild and restart.
rem Close the app window or press Ctrl+C here to stop.
setlocal
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%ProgramFiles%\nodejs;%PATH%"
if not exist node_modules (
  call npm install || goto :fail
)
call npm run tauri dev || goto :fail
exit /b 0

:fail
echo.
echo Launch failed, see the messages above.
pause
exit /b 1
