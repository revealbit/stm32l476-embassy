#![no_std]
#![no_main]

use defmt::info;
use embassy_executor::Spawner;
use embassy_stm32::exti::{self, ExtiInput};
use embassy_stm32::gpio::{Level, Output, Pull, Speed};
use embassy_stm32::{bind_interrupts, interrupt};
use embassy_time::Timer;
use {defmt_rtt as _, panic_probe as _};

bind_interrupts!(struct Irqs {
    EXTI15_10 => exti::InterruptHandler<interrupt::typelevel::EXTI15_10>;
});

/// Blinks LD2 (PA5) forever.
#[embassy_executor::task]
async fn blink(mut led: Output<'static>) {
    loop {
        led.toggle();
        Timer::after_millis(500).await;
    }
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_stm32::init(Default::default());
    info!("Embassy up on NUCLEO-L476RG");

    let led = Output::new(p.PA5, Level::Low, Speed::Low);
    spawner.spawn(blink(led).unwrap());

    // B1 user button (PC13, active low, external pull-up on the Nucleo).
    let mut button = ExtiInput::new(p.PC13, p.EXTI13, Pull::None, Irqs);
    let mut presses: u32 = 0;
    loop {
        button.wait_for_falling_edge().await;
        presses += 1;
        info!("Button pressed {} time(s)", presses);
        Timer::after_millis(50).await; // crude debounce
    }
}
