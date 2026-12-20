<div align="center">

![DualSense Macros: macros de teclado y ratón disparadas desde tu mando DualSense en PC](docs/banner.png)

**Macros de teclado y ratón disparadas desde tu mando DualSense (PS5) en PC.**

[![Licencia MIT](https://img.shields.io/badge/licencia-MIT-8b5cf6)](LICENSE)
![Windows 10/11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-1.95%2B-CE422B?logo=rust&logoColor=white)
![Slint](https://img.shields.io/badge/UI-Slint-2379F4)

[Funciones](#funciones) ·
[Empezar](#empezar) ·
[Cómo funciona](#como-funciona) ·
[Compilar](#compilar) ·
[Preguntas](#preguntas)

</div>

---

Elegís una combinación de botones, un stick, un gatillo o un gesto del touchpad,
y la app manda una secuencia de teclas y ratón con tiempos exactos. Los scripts se
organizan por juego y se activan solos cuando ese juego está al frente.

> [!TIP]
> Convive con Steam Input o DS4Windows: el juego sigue viendo el mando como
> siempre y DualSense Macros solo agrega las teclas.

<a name="funciones"></a>

## <img src="docs/icons/sparkles.svg" width="26" align="absmiddle"> Funciones

### <img src="docs/icons/gamepad.svg" width="22" align="absmiddle"> El mando

| | | |
| :-: | --- | --- |
| <img src="docs/icons/plug.svg" width="20" align="absmiddle"> | **USB y Bluetooth** | Lectura directa por HID, sin drivers extra. |
| <img src="docs/icons/pointer.svg" width="20" align="absmiddle"> | **Dibujo clicable** | Elegís los botones en un dibujo del mando; lo que apretás en el real se ilumina en vivo. |
| <img src="docs/icons/bulb.svg" width="20" align="absmiddle"> | **Luz y vibración** | La barra de luz toma el color del juego (fija, respiración, arcoíris, según la batería o siguiendo los gatillos) y destella al disparar; vibra al prender o apagar un bucle. |
| <img src="docs/icons/mic-off.svg" width="20" align="absmiddle"> | **LED de mute** | Se enciende con las macros en pausa. La barra parpadea en rojo con poca batería. |
| <img src="docs/icons/mouse.svg" width="20" align="absmiddle"> | **Stick como ratón** | Por juego, con velocidad, zona muerta y curva. |
| <img src="docs/icons/trigger.svg" width="20" align="absmiddle"> | **Gatillos adaptativos** | Resistencia en L2 y R2 por juego (suave, fuerte, arma, arco, vibración, pendiente, galope, ametralladora o personalizada) y un golpe al disparar una macro. |
| <img src="docs/icons/gyro.svg" width="20" align="absmiddle"> | **Giroscopio** | Inclinar el mando mueve el ratón (siempre, al mantener un botón o con un dedo en el touchpad), con la calibración de fábrica del mando y corrección de deriva. |
| <img src="docs/icons/target.svg" width="20" align="absmiddle"> | **Zonas muertas** | Para sticks y gatillos gastados, con una pantalla que muestra el valor real y el corregido en vivo. |

### <img src="docs/icons/zap.svg" width="22" align="absmiddle"> Disparadores

| | | |
| :-: | --- | --- |
| <img src="docs/icons/plus.svg" width="20" align="absmiddle"> | **Combinación** | `L1 + X`. Si dos coinciden gana la más grande: `L1 + X` no dispara `X`. |
| <img src="docs/icons/timer.svg" width="20" align="absmiddle"> | **Mantener / toque corto** | Un mismo botón hace una cosa al tocarlo y otra al mantenerlo. |
| <img src="docs/icons/double.svg" width="20" align="absmiddle"> | **Doble toque / al soltar** | Para combos rápidos o acciones al levantar el dedo. |
| <img src="docs/icons/joystick.svg" width="20" align="absmiddle"> | **Stick y gatillos** | Stick hacia una de 8 direcciones, o gatillo pasando un umbral. |
| <img src="docs/icons/swipe.svg" width="20" align="absmiddle"> | **Touchpad** | Deslizar en 4 direcciones, tocar o hacer clic de cada lado. |
| <img src="docs/icons/sequence.svg" width="20" align="absmiddle"> | **Secuencia** | Botones en orden dentro de un tiempo, como en un juego de pelea (`Abajo > Derecha > Cuadrado`). Se graba desde el mando. |
| <img src="docs/icons/gyro.svg" width="20" align="absmiddle"> | **Movimiento** | Sacudir el mando o inclinarlo hacia un lado. |
| <img src="docs/icons/shift.svg" width="20" align="absmiddle"> | **Capas** | "Solo mientras mantengo Mute": el mismo botón dispara otro script con la capa apretada. |

### <img src="docs/icons/layers.svg" width="22" align="absmiddle"> Pasos de una macro

| | | |
| :-: | --- | --- |
| <img src="docs/icons/keyboard.svg" width="20" align="absmiddle"> | **Teclas** | Pulsar, bajar o subir, incluidas las multimedia (volumen, play/pausa…). |
| <img src="docs/icons/mouse.svg" width="20" align="absmiddle"> | **Ratón** | Clic, mover y rueda. |
| <img src="docs/icons/type.svg" width="20" align="absmiddle"> | **Escribir texto** | Con tildes y ñ, a la velocidad que elijas. |
| <img src="docs/icons/repeat.svg" width="20" align="absmiddle"> | **Repetir** | Los N pasos anteriores, las veces que quieras. |
| <img src="docs/icons/shuffle.svg" width="20" align="absmiddle"> | **Variación aleatoria** | ± milisegundos por paso para que no sea siempre idéntico. |
| <img src="docs/icons/clipboard.svg" width="20" align="absmiddle"> | **Plantillas** | Turbo, mantener tecla, spam on/off y escribir un mensaje. |
| <img src="docs/icons/record.svg" width="20" align="absmiddle"> | **Grabación** | Del mando (con tiempos reales), del teclado y ratón, o captura de una tecla. |
| <img src="docs/icons/hourglass.svg" width="20" align="absmiddle"> | **Esperar condición** | Hasta soltar o apretar un botón, o hasta que un punto de la pantalla cambie de color. |
| <img src="docs/icons/profiles.svg" width="20" align="absmiddle"> | **Cambiar perfil** | Pasa al perfil siguiente, al anterior o a uno con nombre. |
| <img src="docs/icons/timeline.svg" width="20" align="absmiddle"> | **Línea de tiempo** | Debajo de los pasos, cada tecla como una barra según cuándo se aprieta y cuánto dura. |

Cada macro corre **una vez**, **mientras mantenés**, en **bucle on/off** o en
**ciclo** <img src="docs/icons/cycle.svg" width="20" align="absmiddle"> (cada toque hace la opción siguiente: arma 1, arma 2, arma 3...),
con la opción de cortar al soltar sin dejar teclas trabadas.

### <img src="docs/icons/profiles.svg" width="22" align="absmiddle"> Organización

| | | |
| :-: | --- | --- |
| <img src="docs/icons/profiles.svg" width="20" align="absmiddle"> | **Perfiles por juego** | Por ejemplo "A pie" y "En auto": cada script elige su perfil y se cambia con un combo del mando. |
| <img src="docs/icons/share.svg" width="20" align="absmiddle"> | **Exportar e importar** | Un juego o un script en un archivo `.dsmacros`. Al importar nunca se pisa nada: lo repetido queda como "(2)". |
| <img src="docs/icons/search.svg" width="20" align="absmiddle"> | **Buscador y atajos** | Filtra por nombre o botón. Ctrl+N, Ctrl+D, Supr, Ctrl+F, F5 y Ctrl+Z (también deshace cambios del editor). Clic derecho en un juego para crear un script, exportar, importar, renombrar o eliminar. |

### <img src="docs/icons/shield.svg" width="22" align="absmiddle"> Seguridad y comodidad

| | | |
| :-: | --- | --- |
| <img src="docs/icons/stop.svg" width="20" align="absmiddle"> | **Parada de emergencia** | Mantener PS un segundo corta todas las macros. |
| <img src="docs/icons/flask.svg" width="20" align="absmiddle"> | **Modo simulación** | No manda nada y muestra en el registro qué habría hecho. |
| <img src="docs/icons/alert.svg" width="20" align="absmiddle"> | **Avisos** | Si el juego corre como administrador o si dos scripts usan el mismo disparador. |
| <img src="docs/icons/activity.svg" width="20" align="absmiddle"> | **En vivo** | El script que se dispara se ilumina en la lista; si dos se disparan juntos, avisa cuáles chocan. |
| <img src="docs/icons/message.svg" width="20" align="absmiddle"> | **Aviso en pantalla** | Un cartel chico sobre el juego (bucles, perfiles, parada). Se activa o apaga en Ajustes, con su esquina. |
| <img src="docs/icons/undo.svg" width="20" align="absmiddle"> | **Deshacer y Papelera** | Al borrar aparece "Deshacer" por un minuto, y todo lo borrado se puede restaurar desde la Papelera durante 7 días. Para borrar un juego con scripts hay que escribir su nombre. |
| <img src="docs/icons/pin.svg" width="20" align="absmiddle"> | **Bandeja del sistema** | Cerrar la ventana la deja funcionando junto al reloj; una sola instancia. |
| <img src="docs/icons/power.svg" width="20" align="absmiddle"> | **Inicio con Windows** | Opcional, arrancando minimizada. |

<a name="empezar"></a>

## <img src="docs/icons/rocket.svg" width="26" align="absmiddle"> Empezar

1. Descargá `dualsense-macros.exe` desde
   [Releases](https://github.com/GianGougeon/DualSenseMacros/releases/latest)
   o [compilalo](#compilar).
2. Conectá el DualSense por USB o Bluetooth y abrí la app.
3. Creá un juego, tocá **Detectar** con el juego al frente para tomar su `.exe`.
4. Agregá un script: elegí el disparador en el dibujo del mando y armá los pasos.
5. Activá el script con su interruptor y listo.

> [!IMPORTANT]
> Si el juego corre como administrador, Windows bloquea las teclas de una app sin
> privilegios. Abrí DualSense Macros con **clic derecho → Ejecutar como
> administrador** (la app te avisa cuando pasa).

<a name="como-funciona"></a>

## <img src="docs/icons/flow.svg" width="26" align="absmiddle"> Cómo funciona

```mermaid
flowchart LR
    A[DualSense] -- USB / Bluetooth --> B[Lectura HID]
    B --> C{¿Coincide un<br/>disparador?}
    C -- sí --> D[Ejecuta los pasos<br/>con sus tiempos]
    D --> E[Teclado y ratón<br/>vía SendInput]
    E --> F[Juego]
    G[.exe al frente] --> C
    D -. luz y vibración .-> A
```

### <img src="docs/icons/folder.svg" width="22" align="absmiddle"> Dónde se guarda todo

La app usa la carpeta **Documentos** de cada usuario y la crea sola la primera vez.
Se guarda apenas cambiás algo; no hay botón de guardar.

```text
Documentos\DualSense Macros\
├── config.json          ajustes generales
├── GTA 6\               cada juego es una carpeta
│   ├── juego.json       cuándo se activa, .exe, color de la barra, stick como ratón
│   └── L1 + R3.json     cada script es un archivo
└── .papelera\           lo borrado, 7 días
```

Para compartir tus macros, tocá **Exportar** en el juego o en un script y pasá
el archivo `.dsmacros`; la otra persona lo abre con el botón de importar de la
barra lateral.

<a name="compilar"></a>

## <img src="docs/icons/wrench.svg" width="26" align="absmiddle"> Compilar

**Requisitos:** Windows 10 u 11 y [Rust](https://rustup.rs) estable 1.95 o más nuevo.

Doble clic en **`compilar.bat`**: compila en modo release y deja el ejecutable en
`dist\DualSense Macros.exe`.

Para desarrollo:

```powershell
cargo run --release
```

```powershell
cargo test
```

<details>
<summary><b>Estructura del código</b></summary>

| Ruta | Qué hace |
| --- | --- |
| `src/hid.rs` | Lectura del DualSense (USB y Bluetooth) y reporte de salida (luz, vibración) |
| `src/pad.rs` | Estado del mando: botones, sticks, gatillos, touchpad |
| `src/keys.rs` | Tabla de teclas (nombre ↔ código virtual) |
| `src/output.rs` | Envío de teclado y ratón con `SendInput` |
| `src/script.rs` | Modelo de scripts, guardado por juego y papelera |
| `src/engine.rs` | Evalúa disparadores y ejecuta secuencias |
| `src/feedback.rs` | Decide la luz, la vibración y los gatillos del mando |
| `src/overlay.rs` | Aviso en pantalla sobre el juego |
| `src/filedialog.rs` | Diálogos de Windows para exportar e importar |
| `src/foreground.rs` | Detecta el `.exe` en primer plano |
| `src/tray.rs` | Ícono de la bandeja, instancia única e inicio con Windows |
| `src/recorder.rs` | Grabación del mando y del teclado/ratón |
| `src/ui/mod.rs` | Conecta la interfaz con el motor |
| `ui/*.slint` | Interfaz (Slint, estilo Fluent oscuro) |

</details>

<a name="preguntas"></a>

## <img src="docs/icons/help.svg" width="26" align="absmiddle"> Preguntas frecuentes

<details>
<summary><b>¿El juego también recibe el botón que dispara la macro?</b></summary>

Sí. La app lee el mando en paralelo y no lo oculta, así que el juego sigue
recibiendo todos los botones. Elegí disparadores que no molesten en el juego
(por ejemplo combinaciones con L1 o gestos del touchpad).

</details>

<details>
<summary><b>Una tecla quedó apretada / una macro no para</b></summary>

Mantené **PS** un segundo (parada de emergencia) o tocá **Detener todo**. Al
cortar una macro siempre se sueltan las teclas que tenía presionadas.

</details>

<details>
<summary><b>¿Puedo probar una macro sin que mande teclas?</b></summary>

Sí: prendé **Simular** en la barra superior y abrí el **Registro** para ver cada
acción con su tiempo.

</details>

<details>
<summary><b>¿Sirve con juegos online?</b></summary>

Técnicamente sí, pero en juegos con anti-trampas usar macros puede ir contra sus
reglas. Usala bajo tu responsabilidad.

</details>

## <img src="docs/icons/scale.svg" width="26" align="absmiddle"> Licencia

[MIT](LICENSE). La interfaz está hecha con [Slint](https://slint.dev), bajo su
licencia Royalty-free.

El dibujo del mando usa contornos de [DSMaster](https://github.com/tassak-dozu/DSMaster) y
[dualshock-tools](https://github.com/dualshock-tools/dualshock-tools.github.io), ambos MIT
(el aviso de sus licencias está al principio de [ui/controller.slint](ui/controller.slint)).

<div align="center">

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg)](https://slint.dev)

</div>
