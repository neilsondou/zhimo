@echo off
REM Full release build: frontend first (Tauri embeds it), then the CUDA host binary.
setlocal
set "CUDA_HOME=C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v13.5"
set "CUDA_PATH=%CUDA_HOME%"
set "PATH=D:\VS\Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja;%CUDA_HOME%\bin;%PATH%"
set "CMAKE_GENERATOR=Ninja"
set "CMAKE_CUDA_ARCHITECTURES=89"
set "LIBCLANG_PATH=D:\Python310\Lib\site-packages\clang\native"
set "CARGO_TARGET_DIR=%~dp0..\target\cuda-release"

cd /d "%~dp0..\crates\ui"
echo [1/2] Building frontend...
call dx build --platform web --release || goto :fail

cd /d "%~dp0.."
echo [2/2] Building host binary with CUDA...
cargo +1.100.0 build --release -p zhimo-app --features cuda || goto :fail

echo.
echo Build OK: %~dp0..\target\cuda-release\release\zhimo-app.exe
goto :eof

:fail
echo Build FAILED
exit /b 1