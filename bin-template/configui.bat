@echo off
rem Open the settings page. Saving writes config.toml in this folder.
rem Close this window when done.
cd /d "%~dp0"
start "" http://127.0.0.1:7878/
tartarus_driver.exe configui
