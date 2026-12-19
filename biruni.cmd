@echo off
setlocal
set "HERE=%~dp0"

if exist "C:\mingw64\bin" set "PATH=C:\mingw64\bin;%PATH%"
if exist "%HERE%biruni.exe" (
    "%HERE%biruni.exe" %*
    exit /b %ERRORLEVEL%
)
if exist "%HERE%target\release\biruni.exe" (
    "%HERE%target\release\biruni.exe" %*
    exit /b %ERRORLEVEL%
)
if exist "%HERE%target\debug\biruni.exe" (
    "%HERE%target\debug\biruni.exe" %*
    exit /b %ERRORLEVEL%
)
if exist "K:\birunicad-build\target\release\biruni.exe" (
    "K:\birunicad-build\target\release\biruni.exe" %*
    exit /b %ERRORLEVEL%
)
if exist "K:\birunicad-build\target\debug\biruni.exe" (
    "K:\birunicad-build\target\debug\biruni.exe" %*
    exit /b %ERRORLEVEL%
)
echo biruni CLI executable not found. Run: cargo build --release
exit /b 1
