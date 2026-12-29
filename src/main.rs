#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod application;
mod bibliotheque;
mod cameras;
mod clavier;
mod composition;
mod dossier;
mod ecrans;
mod gpu;
mod interface;
mod lecture;
mod medias;
mod mise_a_jour;
mod modele;
mod moteur;
mod photomaton;
mod preferences;
mod veille;
mod verification;

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,festicam=info"),
    )
    .init();
    application::lancer()
}
