@echo off
rem Compila DualSense Macros en modo release y deja el ejecutable en dist\
rem Uso: doble clic. Despues abri dist\DualSense Macros.exe (clic derecho > Ejecutar como administrador).
setlocal
pushd "%~dp0"

where cargo >nul 2>nul
if errorlevel 1 (
    echo No se encontro cargo. Instala Rust desde https://rustup.rs y volve a probar.
    goto :fin
)

echo Compilando DualSense Macros (release)...
cargo build --release
if errorlevel 1 (
    echo.
    echo La compilacion fallo. Revisa los errores de arriba.
    goto :fin
)

if not exist dist mkdir dist
copy /y "target\release\dualsense-macros.exe" "dist\DualSense Macros.exe" >nul
if errorlevel 1 (
    echo.
    echo No se pudo copiar el ejecutable: cerra DualSense Macros ^(tambien desde la bandeja^) y volve a correr este script.
    goto :fin
)

echo.
echo Listo: dist\DualSense Macros.exe
echo Para abrirla como administrador: clic derecho sobre el .exe ^> Ejecutar como administrador.
explorer "dist"

:fin
popd
echo.
pause
