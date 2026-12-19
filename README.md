# DualSense Macros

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
- **Disparadores**: combinación de botones, mantener N ms, doble toque, al
  soltar, stick hacia una de 8 direcciones, o gatillo pasando un umbral.
  Si dos combinaciones coinciden gana la más grande (`L1 + X` no dispara `X`).
- **Pasos**: tecla (pulsar, bajar, subir), clic, mover el ratón, rueda o espera,
  cada uno con su retardo en milisegundos.
- **Grabación**: del mando (con los tiempos reales, después asignás teclas),
  del teclado y ratón (termina con F12), o captura de una sola tecla.
- **Modos de ejecución**: una vez, repetir mientras se mantiene, o bucle
  on/off; opción de cortar al soltar sin dejar teclas trabadas.
- **Juegos**: cada juego es una carpeta en `Documentos\DualSense Macros\` con
  un `.json` por script. Se activa siempre, solo con su `.exe` al frente, o nunca.

![Pantalla de inicio](docs/inicio.png)

## Requisitos

- Windows 10 u 11.
- [Rust](https://rustup.rs) estable (1.95 o más nuevo).

## Compilar y ejecutar

```powershell
cargo run --release
```

El ejecutable queda en `target\release\dualsense-macros.exe`.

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
| `src/foreground.rs` | Detecta el `.exe` en primer plano |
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
