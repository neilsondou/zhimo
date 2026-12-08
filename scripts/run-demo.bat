@echo off
rem 知默 demo launcher (release build)
cd /d "%~dp0.."
if not exist "target\cuda-release\release\zhimo-app.exe" (
  echo [zhimo] app not built. run: scripts\build-release.bat
  exit /b 1
)
start "" "target\cuda-release\release\zhimo-app.exe"
