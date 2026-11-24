//! Vendor drivers preserve the upstream claiming order. Specific protocols precede broad probes.
pub mod gaming;
pub mod peripherals;
pub mod system;
use crate::device::PollContext;
pub fn poll(ctx: &mut PollContext<'_>, _native: bool) {
    use gaming as g;
    use peripherals as p;
    p::poll_glorious(ctx);
    p::poll_aula(ctx);
    p::poll_dareu(ctx);
    p::poll_darmoshark(ctx);
    #[cfg(windows)]
    if _native {
        crate::platform::serial::poll(ctx);
    }
    p::poll_atk_keyboard(ctx);
    p::poll_pulsar(ctx);
    p::poll_atk_bitmouse(ctx);
    p::poll_kysona(ctx);
    p::poll_keychron(ctx);
    p::poll_cherry(ctx);
    p::poll_arbiter(ctx);
    p::poll_lamzu(ctx);
    p::poll_endgame(ctx);
    p::poll_endgame_we(ctx);
    p::poll_vaxee(ctx);
    p::poll_wlmouse(ctx);
    p::poll_finalmouse(ctx);
    p::poll_ninjutso(ctx);
    p::poll_sprime(ctx);
    p::poll_rongyuan(ctx);
    p::poll_sonix(ctx);
    p::poll_semico(ctx);
    g::poll_sony_inzone(ctx);
    g::poll_fractal(ctx);
    g::poll_jabra(ctx);
    g::poll_jbl(ctx);
    g::poll_rog(ctx);
    p::poll_zowie(ctx);
    p::poll_royal_kludge(ctx);
    p::poll_mchose(ctx);
    p::poll_rapoo(ctx);
    p::poll_areson(ctx);
    p::poll_mchose_g3(ctx);
    p::poll_msi(ctx);
    p::poll_machenike(ctx);
    p::poll_niceboy(ctx);
    p::poll_mchose_modern(ctx);
    g::poll_mchose_headset(ctx);
    p::poll_misc_mice(ctx);
    p::poll_fantech(ctx);
    g::poll_razer_headset(ctx);
    g::poll_barracuda_pro(ctx);
    g::poll_hyperx(ctx);
    g::poll_logitech_g435_0adf(ctx);
    g::poll_astro(ctx);
    g::poll_logitech(ctx);
    g::poll_razer(ctx);
    g::poll_steelseries_elite(ctx);
    g::poll_steelseries(ctx);
    g::poll_audeze(ctx);
    p::poll_nzxt(ctx);
    g::poll_plantronics(ctx);
    g::poll_corsair(ctx);
    p::poll_coolermaster(ctx);
    g::poll_playstation(ctx);
    g::poll_switch_pro(ctx);
    g::poll_steam_controller(ctx);
    g::poll_gamesir(ctx);
    // APEX 6 reports both charge level and charging state in one reply (PID
    // 0x2502), including while seated on the dock. The dock relay (PID 0x6001)
    // would duplicate the same battery as a second device, so it is not
    // registered here; keep only the controller as one visualization.
    g::poll_flydigi_apex6(ctx);
    g::poll_flydigi(ctx);
    g::poll_gamesir_cyclone(ctx);
    g::poll_eightbitdo(ctx);
    g::poll_beitong(ctx);
}
pub fn poll_tail(ctx: &mut PollContext<'_>) {
    use gaming as g;
    g::poll_moondrop(ctx);
    g::poll_alienware(ctx);
    g::poll_maono(ctx);
}
