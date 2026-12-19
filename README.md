# DualSense Macros

![DualSense Macros: macros de teclado y ratón disparadas desde tu mando DualSense en PC](docs/banner.png)

Macros de teclado y ratón disparadas desde un mando **DualSense (PS5)** en PC.
Elegís una combinación de botones, un stick o un gatillo, y la app manda una
secuencia de teclas con tiempos exactos. Los scripts se organizan por juego y
se activan solos cuando ese juego está en primer plano.

![Editor de un script](docs/editor.png)

## Funciones

- **Lectura directa del mando** por USB y Bluetooth (HID), sin drivers extra.
  Convive con Steam o DS4Windows: el juego sigue viendo el mando normalmente.
- **Dibujo del mando clicable** para elegir botones; lo que apretás en el mando
  real se ilumina en vivo.
- **Disparadores**: combinación de botones, mantener N ms, toque corto, doble
  toque, al soltar, stick hacia una de 8 direcciones, gatillo pasando un umbral,
  o gestos del touchpad (deslizar, tocar o hacer clic de cada lado).
  Si dos combinaciones coinciden gana la más grande (`L1 + X` no dispara `X`), y
  un mismo botón puede hacer una cosa al tocarlo y otra al mantenerlo.
- **Pasos**: tecla (pulsar, bajar, subir, incluidas las multimedia), clic, mover
  el ratón, rueda, espera, escribir un texto o repetir los pasos anteriores N
  veces. Cada paso tiene su retardo en milisegundos y una variación aleatoria
  opcional (±) para que no sea siempre idéntico.
- **Plantillas** listas: turbo, mantener tecla, spam on/off y escribir un mensaje.
- **Stick como ratón** por juego, con velocidad, zona muerta y curva.
- **Grabación**: del mando (con los tiempos reales, después asignás teclas),
  del teclado y ratón (termina con F12), o captura de una sola tecla.
- **Modos de ejecución**: una vez, repetir mientras se mantiene, o bucle
  on/off; opción de cortar al soltar sin dejar teclas trabadas.
- **Juegos**: cada juego es una carpeta en `Documentos\DualSense Macros\` con
  un `.json` por script. Se activa siempre, solo con su `.exe` al frente, o nunca.
- **Luz y vibración**: la barra de luz toma el color del juego activo y destella
  al disparar; el mando vibra al encender o apagar un bucle; el LED de mute se
  enciende con las macros en pausa y la barra parpadea en rojo con poca batería.
- **Seguridad**: mantener PS un segundo corta todas las macros; modo simulación
  con registro de cada acción; aviso si el juego corre como administrador o si
  dos scripts usan el mismo disparador.
- **Deshacer**: al borrar un juego o un script aparece una barra con "Deshacer"
  durante un minuto; lo borrado queda además 7 días en `.papelera`.
- **Bandeja del sistema**: cerrar la ventana la deja funcionando junto al reloj,
  una sola instancia, e inicio opcional con Windows (minimizada).

![Pantalla de inicio](docs/inicio.png)

## Requisitos

- Windows 10 u 11.
- [Rust](https://rustup.rs) estable (1.95 o más nuevo).

## Compilar y ejecutar

Doble clic en `compilar.bat`: compila y deja el ejecutable en
`dist\DualSense Macros.exe`. Si algún juego corre como administrador, abrilo con
clic derecho > Ejecutar como administrador.

Para desarrollo:

```powershell
cargo run --release
```

Para correr los tests:

```powershell
cargo test
```

## Estructura

| Ruta | Qué hace |
| --- | --- |
| `src/hid.rs` | Lectura del DualSense (USB y Bluetooth) |
| `src/pad.rs` | Estado del mando: botones, sticks, gatillos |
| `src/keys.rs` | Tabla de teclas (nombre ↔ código virtual) |
| `src/output.rs` | Envío de teclado y ratón con `SendInput` |
| `src/script.rs` | Modelo de scripts y guardado por juego |
| `src/engine.rs` | Evalúa disparadores y ejecuta secuencias |
| `src/feedback.rs` | Luz y vibración del mando como respuesta |
| `src/foreground.rs` | Detecta el `.exe` en primer plano |
| `src/tray.rs` | Ícono de la bandeja, instancia única e inicio con Windows |
| `src/recorder.rs` | Grabación del mando y del teclado/ratón |
| `src/ui/mod.rs` | Conecta la interfaz con el motor |
| `ui/*.slint` | Interfaz (Slint) |

## Notas

- Si un juego corre como administrador, Windows bloquea las teclas enviadas por
  una app sin privilegios: en ese caso abrí DualSense Macros como administrador.
- En juegos online con anti-trampas usar macros puede ir contra sus reglas. Usala
  bajo tu responsabilidad.

## Licencia

[MIT](LICENSE).

La interfaz está hecha con [Slint](https://slint.dev), bajo su licencia
Royalty-free.

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg)](https://slint.dev)
