@echo off
title ViceCore - PC Runtime
cd /d "%~dp0"
if exist "%~dp0vicecore.ps1" (
  start "" powershell.exe -STA -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "%~dp0vicecore.ps1" %*
) else (
  start "" powershell.exe -STA -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "%~dp0launcher\vicecore.ps1" %*
)
