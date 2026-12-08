@echo off
setlocal

set "EXE=%~dp0samsungcamloader.exe"

if not exist "%EXE%" (
    echo ERROR: samsungcamloader.exe was not found.
    echo Expected location:
    echo "%EXE%"
    echo.
    pause
    exit /b 1
)

echo Starting SamsungCamLoader...
echo.

if "%~1"=="" (
    "%EXE%" start
) else (
    "%EXE%" %*
)

set "EXITCODE=%ERRORLEVEL%"

echo.
echo SamsungCamLoader exited with code: %EXITCODE%
pause
exit /b %EXITCODE%
