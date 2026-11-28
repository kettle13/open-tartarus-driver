@echo off
rem Run the driver in the system tray (no console). Quit from the tray icon menu.
cd /d "%~dp0"
start "" tartarus_driver.exe tray
