@echo off
rem Run the driver with a console window. Stop with Ctrl+C.
cd /d "%~dp0"
tartarus_driver.exe
echo.
echo Driver stopped. Log: "%~dp0logs\run.log"
pause
