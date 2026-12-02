---
name: stm32l476-embassy
description: Use for ANY work in this project (NUCLEO-L476RG, Rust, Embassy): writing or changing firmware, adding peripherals (GPIO, EXTI, UART, I2C, SPI, ADC, timers), building, flashing, reading defmt logs, generating .bin/.hex, debugging probe or link errors, upgrading Embassy crates.
---

# STM32L476 + Embassy project skill

Playbook for working on this repository: Rust firmware for the NUCLEO-L476RG board
(STM32L476RG, Cortex-M4F, 1 MB flash, 128 KB RAM) on the Embassy async framework, flashed and
logged with probe-rs through the board's onboard ST-LINK/V2-1.

The hardware context is described here and in `embedded.yaml`, so do not ask the user for it again.
Ask only about things that are genuinely missing (for example, which pins a new sensor is wired to).

## 1. Load context first (cheap, always)

```bash
cat embedded.yaml Cargo.toml src/main.rs
```

- `embedded.yaml`: board, pins in use, peripherals, debug setup, known quirks.
- `README.md`: user-facing build/flash/binary instructions. Keep it in sync when commands change.
- `Cargo.lock` holds the exact dependency versions. At the time of writing: embassy-stm32 0.6.0,
  embassy-executor 0.10.0, embassy-time 0.5.1, embassy-sync 0.8.0, defmt 1.2, probe-rs-tools 0.32,
  Rust edition 2024. If `Cargo.lock` shows other versions, trust it over this file.

## 2. Check the local environment once per session

The machine may differ from the one this project was developed on. Check before flashing:

```bash
export PATH=$HOME/.cargo/bin:$PATH
rustup target list --installed | grep thumbv7em-none-eabihf   # else: rustup target add thumbv7em-none-eabihf
probe-rs --version                                            # else: cargo install probe-rs-tools --locked
probe-rs list                                                 # connected debug probes
which arm-none-eabi-objcopy cargo-objcopy                     # tools for .bin/.hex (either is enough)
```

Do not install system packages or udev rules without asking the user (they need sudo).

## 3. Known hardware and probe-rs quirks

| Symptom / fact | What to do |
|----------------|------------|
| Hot attach to running Embassy firmware fails with `SwdDpWait` / `Connecting to the chip was unsuccessful` | Pass `--connect-under-reset` (the Nucleo wires NRST to the ST-LINK) |
| More than one debug probe connected: probe-rs prompts for a selection, fails without a terminal (`Failed to parse probe index`) | Pass `--probe 0483:374b` (ST-LINK/V2-1 VID:PID); if several ST-LINKs are connected, add the serial: `--probe 0483:374b:<serial>` from `probe-rs list`. The env var `PROBE_RS_PROBE` works too |
| `interface is busy (errno 16)` | Another process owns the probe: `ps aux \| grep -E "probe-rs\|openocd\|st-util"`. If it is the user's own session, **do not kill it**; ask them to stop it |
| `probe-rs run` never exits on its own | Capture logs with a time limit and SIGINT, into a file (section 4) |
| Permission denied opening the probe (Linux) | The user must install the probe-rs udev rules: https://probe.rs/docs/getting-started/probe-setup/ |
| ST-LINK virtual COM port (VCP) | Linux: `/dev/serial/by-id/usb-STMicroelectronics_STM32_STLink_*-if02` (usually `/dev/ttyACM0`) |
| The ST-LINK also mounts a USB drive `NODE_L476RG` | Copying a `.bin` onto it flashes the board |

The `cargo run` runner is configured in `.cargo/config.toml`. If it lacks `--connect-under-reset` or the
probe selection needed on this machine, either tell the user the exact line to change, or call
`probe-rs run` directly with the flags below.

## 4. Commands

```bash
export PATH=$HOME/.cargo/bin:$PATH
P="--chip STM32L476RGTx --connect-under-reset"   # add --probe 0483:374b if several probes are connected
ELF=target/thumbv7em-none-eabihf/debug/stm32l476-embassy      # or .../release/...
LOG=$(mktemp)                                                 # or a session scratch directory

cargo build                       # debug (opt-level "s")
cargo build --release             # release (LTO, codegen-units 1)

# Flash + capture defmt log for N seconds (non-interactive)
(timeout -s INT 10 probe-rs run $P $ELF > $LOG 2>&1; true); grep -v SwdDpWait $LOG | tail -20

# Flash only, then reset
probe-rs download $P $ELF && probe-rs reset $P

# Binary files (base address 0x08000000)
arm-none-eabi-objcopy -O binary $ELF target/firmware.bin      # or: cargo objcopy --release -- -O binary target/firmware.bin
arm-none-eabi-objcopy -O ihex   $ELF target/firmware.hex
arm-none-eabi-size $ELF                                       # or: cargo size --release

# Read a register (DBGMCU_IDCODE: expect 0x10076415, DEV_ID 0x415 = STM32L47x/L48x)
probe-rs read b32 $P 0xE0042000 1

# UART (VCP) capture
TTY=$(ls /dev/serial/by-id/*STLink*-if02); stty -F $TTY 115200 raw -echo; timeout 5 cat $TTY
```

Verify on hardware after every functional change when a board is connected: build, flash, check the
log output (and VCP output if UART is involved). Report what was observed, not what is expected.
Things only the user can see (LED, button) must be stated as "please confirm".
If no board is connected, say that the change was only compiled.

## 5. Look up APIs in the local crate sources, never from memory

Embassy APIs change between releases. Examples already hit in this project: the executor feature
`arch-cortex-m` became `platform-cortex-m`; the task function returns a `Result` that is unwrapped inside
`spawner.spawn(...)`; `ExtiInput::new` and DMA-based drivers take an `Irqs` binding.
Before writing code against a driver, grep the exact version that `Cargo.lock` uses:

```bash
R=$(ls -d ~/.cargo/registry/src/*/ | head -1)            # crates.io source cache (run `cargo fetch` first)
ls $R | grep -E "embassy|stm32-metapac"                   # versions present
grep -n "pub fn new" -A 15 $R/embassy-stm32-0.6.0/src/i2c/mod.rs
grep -rn "DMA1_CH" $R/embassy-stm32-0.6.0/src/ | head
```

Chip metadata (pins, alternate functions, DMA channel to peripheral mapping, IRQ names) is in the
`stm32-metapac` crate in the same directory: grep it for `STM32L476RG` or peripheral names.
Upstream examples for this family live in `examples/stm32l4` of the embassy git repository; they may
target a newer API than the version in `Cargo.lock`, so compare them against the local sources.

## 6. Embassy patterns (verified to compile with the versions above)

**Skeleton / tasks**

```rust
#[embassy_executor::task]
async fn blink(mut led: Output<'static>) { loop { led.toggle(); Timer::after_millis(500).await; } }

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_stm32::init(Default::default());
    spawner.spawn(blink(Output::new(p.PA5, Level::Low, Speed::Low)).unwrap()); // unwrap INSIDE spawn
}
```

Task arguments must be `'static` (pass owned drivers, `Peri<'static, _>`, or `&'static` from `StaticCell`).
A task function runs at most `pool_size` instances at once: `#[embassy_executor::task(pool_size = 2)]`.

**Interrupt bindings** (one `bind_interrupts!` per binary, listing every IRQ any async driver needs)

```rust
use embassy_stm32::{bind_interrupts, dma, exti, interrupt, peripherals, usart};
bind_interrupts!(struct Irqs {
    EXTI15_10     => exti::InterruptHandler<interrupt::typelevel::EXTI15_10>;
    USART2        => usart::InterruptHandler<peripherals::USART2>;
    DMA1_CHANNEL7 => dma::InterruptHandler<peripherals::DMA1_CH7>;
    DMA1_CHANNEL6 => dma::InterruptHandler<peripherals::DMA1_CH6>;
});
```

**EXTI button**: `ExtiInput::new(p.PC13, p.EXTI13, Pull::None, Irqs)` then `.wait_for_falling_edge().await`.

**80 MHz clock** (the default is MSI 4 MHz). Verified on hardware: RCC_CFGR.SWS = 3 (PLL),
PLLCFGR PLLSRC = 2 (HSI16), PLLM = 0 (/1), PLLN = 10, PLLR = 0 (/2), and
`embassy_stm32::rcc::clocks(&p.RCC).sys` reports 80 MHz. Do not glob-import `rcc::*` next to
`embassy_stm32::Config`: `rcc::Config` shadows it.

```rust
fn clocks_80mhz() -> embassy_stm32::Config {
    use embassy_stm32::rcc::*;
    let mut c = embassy_stm32::Config::default();
    c.rcc.hsi = true;
    c.rcc.pll = Some(Pll {
        source: PllSource::HSI, prediv: PllPreDiv::DIV1, mul: PllMul::MUL10,
        divp: None, divq: None, divr: Some(PllRDiv::DIV2),   // 16 * 10 / 2 = 80 MHz
    });
    c.rcc.sys = Sysclk::PLL1_R;
    c
}
```

**Async UART on the VCP** (USART2, DMA1 CH7 = TX, CH6 = RX). Verified on hardware together with the
80 MHz clock: clean 115200 8N1 output on the ST-LINK VCP. The host may see one `0x00` byte when the
pin is first configured after reset; ignore or flush it on the host side.

To check the clock tree at runtime (needs the `unstable-pac` feature, already enabled):

```rust
let cfgr = embassy_stm32::pac::RCC.cfgr().read();
info!("SWS={} sysclk={}", cfgr.sws().to_bits(), embassy_stm32::rcc::clocks(&p.RCC).sys.to_hertz());
```

```rust
let mut uart = Uart::new(p.USART2, p.PA3 /*rx*/, p.PA2 /*tx*/, p.DMA1_CH7, p.DMA1_CH6, Irqs,
                         usart::Config::default()).unwrap();   // 115200 8N1 default
uart.write(b"hello\r\n").await.unwrap();
```

**Async I2C** signature: `I2c::new(peri, scl, sda, tx_dma, rx_dma, Irqs, config)`; `Irqs` must bind
`I2Cx_EV => i2c::EventInterruptHandler<I2Cx>`, `I2Cx_ER => i2c::ErrorInterruptHandler<I2Cx>` and both DMA channels.

## 7. NUCLEO-L476RG pin map (check before assigning pins)

| Function | Pin | Note |
|----------|-----|------|
| LD2 green LED | PA5 | same pin as Arduino D13 / SPI1_SCK: SPI1 on PA5 takes over the LED |
| B1 user button | PC13 | active low, external pull-up, EXTI13 -> `EXTI15_10` IRQ |
| VCP USART2 TX / RX | PA2 / PA3 | Arduino D1 / D0 are wired to the VCP by default (solder bridges) |
| Arduino D15 / D14 (I2C1 SCL / SDA) | PB8 / PB9 | |
| Arduino D13 / D12 / D11 (SPI1 SCK / MISO / MOSI) | PA5 / PA6 / PA7 | |
| Arduino D10 | PB6 | |
| Arduino A0 / A1 / A2 / A3 / A4 / A5 | PA0 / PA1 / PA4 / PB0 / PC1 / PC0 | |
| SWD | PA13 / PA14 | never reuse |
| LSE crystal 32.768 kHz | PC14 / PC15 | X2 fitted on MB1136 |

Before using a pin, check `embedded.yaml` for conflicts, and confirm the alternate function exists by
grepping `stm32-metapac` or letting the compiler check it (typed `Peri` arguments reject wrong pins).
For the full pinout see ST user manual UM1724 (STM32 Nucleo-64 boards).

## 8. Workflow for a change

1. Load context (section 1) and check the environment (section 2). Ask only for missing wiring or requirements.
2. Look up the driver API in the local sources (section 5).
3. Edit `src/` (split into modules once `main.rs` grows past about 150 lines).
4. `cargo build`; fix errors using the compiler's `help:` lines and the crate source.
5. Flash and capture the log (section 4); verify behavior.
6. Update `embedded.yaml` (pins, peripherals), `README.md` if commands changed, and this skill when a new
   fact or API gotcha is learned. Keep each entry short, verified, and free of machine-specific details
   (paths, serial numbers, local tool setups) so the repository stays usable by others.

## 9. Style

- `#![no_std]`, `#![no_main]`, `defmt` for logging (`info!`, `warn!`, `error!`), `panic-probe` for panics.
- No `unwrap()` on runtime errors in loops that should survive (UART/I2C errors): log and continue.
- Prefer async drivers and `await` over busy-waiting; use `embassy_time::Timer`, never `cortex_m::asm::delay`.
- Shared state between tasks: `embassy_sync` (`Channel`, `Signal`, `Mutex<CriticalSectionRawMutex, _>`).
- Use plain hyphens, commas, colons or parentheses in text; no em dashes or en dashes.
