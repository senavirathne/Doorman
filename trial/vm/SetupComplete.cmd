rem Windows runs this at the end of its setup, before anyone logs in.
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0set-up.ps1"
