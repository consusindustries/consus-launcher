@echo off
rem consus: installed with Consus Launcher, which reads it nowhere else.
rem It runs the launcher to set up the tool, then the tool.
setlocal
for /f "tokens=2 delims=:." %%c in ('chcp') do set "CONSUS_CP=%%c"
chcp 65001 >nul
set "CONSUS_SCRIPT=%TEMP%\consus-%RANDOM%-%RANDOM%.cmd"
del "%CONSUS_SCRIPT%" >nul 2>&1
"%~dp0..\consus-launcher.exe" --consus-command "%CONSUS_SCRIPT%" %*
if exist "%CONSUS_SCRIPT%" (call "%CONSUS_SCRIPT%") else (1>&2 echo consus: Consus Launcher could not be started. Open it once, then try again.& cmd /c exit 1)
set "CONSUS_EXIT=%ERRORLEVEL%"
del "%CONSUS_SCRIPT%" >nul 2>&1
chcp %CONSUS_CP% >nul
exit /b %CONSUS_EXIT%
