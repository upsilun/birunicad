@echo off
setlocal
set "HERE=%~dp0"

if exist "C:\mingw64\bin" set "PATH=C:\mingw64\bin;%PATH%"
if exist "%HERE%birunicad.exe" (
    start "" "%HERE%birunicad.exe" %*
    exit /b 0
)
if exist "%HERE%target\release\birunicad.exe" (
    start "" "%HERE%target\release\birunicad.exe" %*
    exit /b 0
)
if exist "%HERE%target\debug\birunicad.exe" (
    start "" "%HERE%target\debug\birunicad.exe" %*
    exit /b 0
)
if exist "K:\birunicad-build\target\release\birunicad.exe" (
    start "" "K:\birunicad-build\target\release\birunicad.exe" %*
    exit /b 0
)
if exist "K:\birunicad-build\target\debug\birunicad.exe" (
    start "" "K:\birunicad-build\target\debug\birunicad.exe" %*
    exit /b 0
)
echo BiruniCAD executable not found. Run: cargo build --release
exit /b 1
