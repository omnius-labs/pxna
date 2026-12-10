@echo off
setlocal
chcp 65001 >nul
cd /d "%~dp0"
if errorlevel 1 (
  echo Failed to change to the package folder.
  pause
  exit /b 1
)

if not exist "%~dp0pxna-daemon.exe" (
  echo pxna-daemon.exe was not found.
  echo Keep all files from the zip in the same folder and run start.bat from there.
  pause
  exit /b 1
)

if not exist "library" mkdir "library"
if not exist "state" mkdir "state"

echo.
echo Pxna is starting.
echo Open http://127.0.0.1:6050/ in your browser.
echo Press Ctrl+C to stop.
echo.

"%~dp0pxna-daemon.exe" start --config-dir "."
pause
