@echo off
title ViceCore - PC Runtime
cd /d "%~dp0"
if exist "%~dp0vicecore.ps1" (
    start "" powershell.exe -STA -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "%~dp0vicecore.ps1" %*
) else if exist "%~dp0launcher\vicecore.ps1" (
    start "" powershell.exe -STA -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "%~dp0launcher\vicecore.ps1" %*
) else (
    echo ViceCore launcher script not found. Download the packaged release from GitHub Releases.
    pause
)
