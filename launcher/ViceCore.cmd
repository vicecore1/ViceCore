@echo off
title ViceCore - GTA VI PC Runtime
cd /d "%~dp0"
start "" powershell.exe -STA -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "%~dp0vicecore.ps1" %*
