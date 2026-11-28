@echo off
rem Read-only input diagnostic: shows what each Tartarus control sends.
rem Sends NO input. Runs for 60 seconds (pass a number to change, e.g. probe.bat 120).
rem Quit Razer Synapse and the driver (start.bat / tray) before running this.
cd /d "%~dp0"
set SECS=%1
if "%SECS%"=="" set SECS=60
tartarus_driver.exe probe %SECS%
echo.
echo Log saved to: "%~dp0logs\run.log"
pause
