@echo off
set "PATH=C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v13.5\bin;%PATH%"
cd /d "%~dp0target\cuda-release\release"
start "" zhimo-app.exe
