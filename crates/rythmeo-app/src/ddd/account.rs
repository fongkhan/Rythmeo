//! « Se connecter à DDD » : code d'appareil, offre, déconnexion.

use super::{site_of, Task};
use crate::app::App;
use crate::dialogs::{close_button, Answer, Dialog};
use eframe::egui::{self, RichText, Ui};
use rythmeo_ddd::api::{self, Device, Plan};
use rythmeo_ddd::session::{Account, Fresh};
use rythmeo_ddd::upload::Uploader;
#[cfg(debug_assertions)]
use rythmeo_ddd::Origin;
use rythmeo_ddd::{upload, works};

#[derive(Default)]
pub struct AccountForm {
    /// Serveur de test, dans une version de développement seulement.
    #[cfg(debug_assertions)]
    address: String,
    proxy: String,
    /// Déconnexion demandée : effacer le cache, effacer ce que DDD garde.
    leave: Option<(bool, bool)>,
}

#[derive(Default)]
enum Login {
    #[default]
    No,
    Asking(Task<Device>),
    Waiting { code: String, uri: String, safe: bool, task: Task<(Fresh, Account)> },
    /// « Est-ce bien votre compte ? » Rien n'est encore rangé.
    Confirm(Fresh, Account),
    /// Rangé ; faux : oublié à la fermeture.
    Opening(Account, Task<bool>),
}

#[derive(Default)]
pub struct State {
    login: Login,
    plan: Option<Task<Plan>>,
    info: Option<Plan>,
    leaving: Option<Task<Option<String>>>,
    message: String,
    forgetful: bool,
}

impl State {
    pub fn busy(&self) -> bool {
        self.plan.is_some() || self.leaving.is_some() || !matches!(self.login, Login::No | Login::Confirm(..))
    }
}

impl App {
    pub fn open_ddd_account(&mut self) {
        let form = AccountForm {
            #[cfg(debug_assertions)]
            address: self.settings.ddd_site().into(),
            proxy: self.settings.ddd_proxy.clone(),
            leave: None,
        };
        self.ddd.account.message.clear();
        self.open_dialog_window(Dialog::DddAccount(form));
        if self.connected() {
            self.read_plan();
        }
    }

    fn read_plan(&mut self) {
        self.ddd.account.plan = Some(self.task(|s, p| api::plan(&s.link(), p)));
    }

    fn start_login(&mut self, f: &AccountForm) {
        #[cfg(debug_assertions)]
        match Origin::parse(if f.address.trim().is_empty() { rythmeo_ddd::SITE } else { &f.address }) {
            Err(e) => {
                self.ddd.account.message = e.to_string();
                return;
            }
            Ok(o) => self.settings.set_ddd_site(o.as_str()),
        }
        self.settings.ddd_proxy = f.proxy.trim().into();
        self.settings.save();
        self.ddd.account.message.clear();
        self.ddd.account.login = Login::Asking(self.task(|s, p| api::ask_device(&s.client, env!("CARGO_PKG_VERSION"), p)));
    }

    /// Ferme sur DDD une session que la personne n'a pas reconnue.
    fn refuse_login(&mut self, f: Fresh) {
        let _ = std::mem::replace(&mut self.ddd.account.login, Login::No);
        let (open, address, proxy) = (self.ddd.site.clone(), self.settings.ddd_site().to_string(), self.settings.ddd_proxy.clone());
        std::thread::spawn(move || {
            if let Ok(s) = site_of(&open, &address, &proxy) {
                api::close(&s.client, &f.refresh);
            }
        });
    }

    pub(super) fn account_closed(&mut self) {
        match std::mem::take(&mut self.ddd.account.login) {
            Login::Confirm(f, _) => self.refuse_login(f),
            // Déjà acceptée : elle se range.
            l @ Login::Opening(..) => self.ddd.account.login = l,
            _ => {}
        }
    }

    pub(super) fn account_tick(&mut self) {
        match std::mem::take(&mut self.ddd.account.login) {
            Login::Asking(t) => match t.poll() {
                None => self.ddd.account.login = Login::Asking(t),
                Some(Err(e)) => self.ddd.account.message = e.advice(),
                Some(Ok(d)) => {
                    let (code, uri, safe) = (d.user_code.clone(), d.uri.clone(), d.safe);
                    if safe && !cfg!(test) {
                        let _ = open::that(&uri);
                    }
                    let task = self.task(move |s, p| api::wait_device(&s.client, &d, p));
                    self.ddd.account.login = Login::Waiting { code, uri, safe, task };
                }
            },
            Login::Waiting { code, uri, safe, task } => match task.poll() {
                None => self.ddd.account.login = Login::Waiting { code, uri, safe, task },
                Some(Err(e)) => self.ddd.account.message = e.advice(),
                Some(Ok((f, a))) => self.ddd.account.login = Login::Confirm(f, a),
            },
            Login::Opening(a, t) => match t.poll() {
                None => self.ddd.account.login = Login::Opening(a, t),
                Some(Err(e)) => self.ddd.account.message = e.advice(),
                Some(Ok(kept)) => {
                    self.settings.ddd_account = a.username;
                    self.settings.save();
                    self.ddd.account.forgetful = !kept;
                    self.read_plan();
                    self.refresh_stems();
                }
            },
            l => self.ddd.account.login = l,
        }
        if let Some(r) = self.ddd.account.plan.as_ref().and_then(Task::poll) {
            self.ddd.account.plan = None;
            match r {
                Ok(plan) => self.ddd.account.info = Some(plan),
                Err(e) => self.ddd.account.message = self.ddd_error(&e),
            }
        }
        if let Some(r) = self.ddd.account.leaving.as_ref().and_then(Task::poll) {
            self.ddd.account.leaving = None;
            self.settings.ddd_account.clear();
            self.settings.save();
            self.ddd.account.info = None;
            self.refresh_stems();
            self.ddd.account.message = match r {
                Ok(None) => "Déconnecté de DDD.".into(),
                Ok(Some(e)) => format!("Déconnecté de DDD, mais tout n'y a pas été effacé : {e}"),
                Err(e) => e.advice(),
            };
        }
    }

    fn leave_ddd(&mut self, cache: bool, remote: bool) {
        self.unmark();
        self.ddd.send = None;
        self.ddd.works.stop();
        self.ddd.forget_takes();
        self.ddd.account.plan = None;
        self.ddd.account.leaving = Some(self.task(move |s, p| {
            let link = s.link();
            let mut trouble = None;
            if remote {
                let erase = || -> rythmeo_ddd::Result<()> {
                    let who = s.session.account()?.map(|a| a.id).unwrap_or_default();
                    let up = Uploader::new(&link, &who, &s.cache);
                    for e in upload::list(&link, p)? {
                        if e.etat != upload::Etat::Consomme {
                            up.abandon(&e.id)?;
                        }
                    }
                    for w in works::list(&link, p)? {
                        works::delete(&link, p, &w.id)?;
                    }
                    Ok(())
                };
                trouble = erase().err().map(|e| e.advice());
            }
            if cache {
                let _ = std::fs::remove_dir_all(s.dir());
                let _ = std::fs::remove_dir_all(s.cache.join("remux"));
                for f in ["envois.json", "empreintes.json", "demandes.json"] {
                    let _ = std::fs::remove_file(s.cache.join(f));
                }
            }
            s.disconnect()?;
            Ok(trouble)
        }));
    }

    pub fn ddd_account(&mut self, ui: &mut Ui, f: &mut AccountForm) -> Answer {
        ui.set_width(440.0);
        if !self.ddd.account.message.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &self.ddd.account.message);
            ui.add_space(6.0);
        }
        if self.ddd.account.leaving.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Déconnexion…");
            });
            return Answer::None;
        }
        if self.connected() {
            return self.account_page(ui, f);
        }
        let mut cancel = false;
        match &self.ddd.account.login {
            Login::No => {
                ui.label("La connexion à DDD est facultative : Rythmeo fonctionne entièrement sans elle.");
                crate::views::note(ui, "Elle demande un compte DDD avec l'offre Studio, Pro ou Bêta Studio. Le mot de passe se tape dans le navigateur, jamais dans Rythmeo.");
                if ui.link("Pas encore de compte ? En créer un sur le site de DDD").clicked() {
                    let _ = open::that(format!("{}/signup", self.settings.ddd_site()));
                }
                ui.add_space(8.0);
                #[cfg(debug_assertions)]
                {
                    ui.label("Adresse du site DDD (version de développement) :");
                    ui.add(egui::TextEdit::singleline(&mut f.address).hint_text(rythmeo_ddd::SITE).desired_width(420.0));
                }
                #[cfg(not(debug_assertions))]
                ui.label(format!("Site : {}", rythmeo_ddd::SITE));
                egui::CollapsingHeader::new("Proxy").id_salt("ddd_proxy").show(ui, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut f.proxy).hint_text("http://proxy:3128").desired_width(400.0));
                    crate::views::note(ui, "Laissez vide sans proxy. Un proxy avec nom et mot de passe n'est pas pris en charge.");
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add(crate::views::primary("Se connecter")).clicked() {
                        self.start_login(f);
                    }
                    cancel = ui.button("Fermer").clicked();
                });
                return if cancel { Answer::Cancel } else { Answer::None };
            }
            Login::Asking(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("Connexion à {}…", self.settings.ddd_site()));
                });
                cancel = ui.button("Annuler").clicked();
            }
            Login::Waiting { code, uri, safe, task } => {
                ui.label(format!("Connexion à {}", self.settings.ddd_site()));
                ui.label(if *safe { "Tapez ce code dans la page qui s'est ouverte :" } else { "Tapez ce code sur la page de connexion des applications du site :" });
                ui.vertical_centered(|ui| ui.label(RichText::new(code).monospace().size(40.0).strong()));
                if *safe {
                    if ui.button("Rouvrir la page").clicked() {
                        let _ = open::that(uri);
                    }
                } else {
                    crate::views::note(ui, format!("La page annoncée n'est pas celle du site : Rythmeo ne l'ouvre pas. ({uri})"));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(match task.progress.phase() {
                        rythmeo_ddd::Phase::Waiting(_) => task.progress.label(),
                        _ => "En attente…".into(),
                    });
                    cancel = ui.button("Annuler").clicked();
                });
            }
            Login::Confirm(..) => {
                let Login::Confirm(_, a) = &self.ddd.account.login else { return Answer::None };
                ui.label(format!("Connecté en tant que {} : est-ce bien votre compte ?", a.username));
                let mut yes = None;
                ui.horizontal(|ui| {
                    if ui.button("Oui").clicked() {
                        yes = Some(true);
                    }
                    if ui.button("Non").clicked() {
                        yes = Some(false);
                    }
                });
                if let Some(yes) = yes {
                    if let Login::Confirm(fresh, a) = std::mem::take(&mut self.ddd.account.login) {
                        if yes {
                            self.accept_login(fresh, a);
                        } else {
                            self.refuse_login(fresh);
                            self.ddd.account.message = "Connexion refusée : la session a été fermée.".into();
                        }
                    }
                }
            }
            Login::Opening(..) => {
                ui.spinner();
            }
        }
        if cancel {
            self.ddd.account.login = Login::No;
        }
        Answer::None
    }

    fn accept_login(&mut self, f: Fresh, a: Account) {
        let who = a.clone();
        self.ddd.account.login = Login::Opening(a, self.task(move |s, _| {
            // Une session qui ne se range pas ne reste pas ouverte sur DDD.
            s.session.open(f.clone(), who).inspect_err(|_| api::close(&s.client, &f.refresh))?;
            Ok(s.session.kept())
        }));
    }

    #[cfg(test)]
    pub fn login_code(&self) -> Option<String> {
        match &self.ddd.account.login {
            Login::Waiting { code, safe: false, .. } => Some(code.clone()),
            _ => None,
        }
    }

    #[cfg(all(test, debug_assertions))]
    pub fn begin_login(&mut self, address: &str) {
        self.start_login(&AccountForm { address: address.into(), ..Default::default() });
    }

    /// Répond oui à « est-ce bien votre compte ? » ; faux si la question n'est pas posée.
    #[cfg(test)]
    pub fn confirm_login(&mut self) -> bool {
        match std::mem::take(&mut self.ddd.account.login) {
            Login::Confirm(f, a) => {
                self.accept_login(f, a);
                true
            }
            l => {
                self.ddd.account.login = l;
                false
            }
        }
    }

    #[cfg(test)]
    pub fn quit_ddd(&mut self) {
        self.leave_ddd(true, true);
    }

    #[cfg(test)]
    pub fn plan_shown(&self) -> Option<(String, Option<f64>)> {
        let p = self.ddd.account.info.as_ref()?;
        Some((p.name.clone(), p.minutes.map(|m| m.0)))
    }

    fn account_page(&mut self, ui: &mut Ui, f: &mut AccountForm) -> Answer {
        ui.label(format!("Compte : {}", self.settings.ddd_account));
        ui.label(format!("Site : {}", self.settings.ddd_site()));
        if self.ddd.account.forgetful {
            crate::views::note(ui, "Cet ordinateur n'a pas de trousseau : la connexion s'oubliera à la fermeture de Rythmeo.");
        }
        match &self.ddd.account.info {
            Some(plan) => {
                ui.label(format!("Offre : {}", plan.name));
                if let Some((left, max)) = plan.minutes.filter(|_| plan.rythmeo) {
                    ui.label(format!("Minutes de traitement restantes : {left:.0} sur {max:.0}"));
                }
                if !plan.rythmeo {
                    ui.label("Cette offre ne comprend pas Rythmeo. Vous pouvez encore vous déconnecter et effacer vos données.");
                    self.prices(ui);
                }
            }
            None if self.ddd.account.plan.is_some() => {
                ui.spinner();
            }
            None => {}
        }
        for name in self.settings.ddd_voices.clone() {
            ui.horizontal(|ui| {
                ui.label(format!("Analyse des prises de {name} : accord donné."));
                if ui.small_button("Retirer l'accord").clicked() {
                    self.withdraw_consent(&name);
                }
            });
        }
        ui.add_space(8.0);
        match &mut f.leave {
            None => {
                let mut out = false;
                let a = {
                    ui.separator();
                    ui.horizontal(|ui| {
                        out = ui.button("Se déconnecter…").clicked();
                        if ui.button("Actualiser").clicked() {
                            self.ddd.account.message.clear();
                            self.read_plan();
                        }
                        if ui.button("Fermer").clicked() { Answer::Cancel } else { Answer::None }
                    }).inner
                };
                if out {
                    f.leave = Some((false, false));
                }
                a
            }
            Some((cache, remote)) => {
                ui.separator();
                ui.checkbox(cache, "Effacer aussi les résultats gardés sur cet ordinateur");
                ui.checkbox(remote, "Effacer aussi mes envois et mes traitements gardés sur DDD");
                crate::views::note(ui, "Les vidéos déjà créées dans vos projets DDD y restent.");
                let (cache, remote) = (*cache, *remote);
                let mut go = None;
                ui.horizontal(|ui| {
                    if ui.button("Se déconnecter").clicked() {
                        go = Some(true);
                    }
                    if ui.button("Annuler").clicked() {
                        go = Some(false);
                    }
                });
                match go {
                    Some(true) => {
                        self.leave_ddd(cache, remote);
                        f.leave = None;
                    }
                    Some(false) => f.leave = None,
                    None => {}
                }
                Answer::None
            }
        }
    }

    fn prices(&self, ui: &mut Ui) {
        if ui.link("Voir les tarifs").clicked() {
            let _ = open::that(prices_page(self.settings.ddd_site()));
        }
    }

    /// Message d'erreur, avec les tarifs si c'est l'offre qui manque.
    pub(super) fn trouble(&self, ui: &mut Ui, text: &str) {
        ui.colored_label(ui.visuals().warn_fg_color, text);
        if self.prices_for(text).is_some() {
            self.prices(ui);
        }
    }

    /// Page des tarifs, si c'est l'offre qui manque.
    pub(super) fn prices_for(&self, text: &str) -> Option<String> {
        self.ddd.priced.contains(text).then(|| prices_page(self.settings.ddd_site()))
    }

    /// Boîte affichée à la place d'une autre quand la session est finie.
    pub(super) fn ask_connection(&mut self, ui: &mut Ui) -> Answer {
        ui.label("Connectez-vous d'abord à DDD, par le menu DDD.");
        close_button(ui)
    }
}

/// Page des tarifs, dans la langue de Rythmeo.
fn prices_page(site: &str) -> String {
    format!("{site}/fr/tarifs")
}
