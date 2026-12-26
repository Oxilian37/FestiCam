#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod application;
mod cameras;
mod composition;
mod dossier;
mod ecrans;
mod gpu;
mod lecture;
mod medias;
mod modele;
mod moteur;
mod preferences;
mod son;
mod veille;

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,festicam=info"),
    )
    .init();
    application::lancer()
}
