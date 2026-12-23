// Le premier bouton suit l'ordinateur du visiteur ; sans réponse sûre, il reste sur Windows.
const systeme = navigator.userAgent;
const autre = /Macintosh/.test(systeme) && !navigator.maxTouchPoints ? 'Mac' : /Linux x86_64/.test(systeme) ? 'Linux' : '';
if (autre) {
  const principal = document.querySelector('#principal');
  principal.textContent = `Télécharger pour ${autre}`;
  principal.href = '#telecharger';
  document.querySelector('#autres').textContent = 'Toutes les versions';
}

// Bande : en pause hors de l'écran, au clic, et d'office si les animations sont réduites.
const bande = document.querySelector('[data-bande]');
const bouton = bande.querySelector('.pause');
let arret = matchMedia('(prefers-reduced-motion: reduce)').matches;
let visible = true;
const regler = () => {
  bande.classList.toggle('defile', visible && !arret);
  bouton.textContent = arret ? 'Lecture' : 'Pause';
};
bouton.addEventListener('click', () => { arret = !arret; regler(); });
new IntersectionObserver(([e]) => { visible = e.isIntersecting; regler(); }).observe(bande);
regler();

// Essai : le texte s'étire de son début jusqu'à la flèche.
const essai = document.querySelector('.essai');
const curseur = essai.querySelector('input');
const texte = essai.querySelector('.essai-texte');
const etirer = () => {
  const poignee = 28;
  const fin = poignee / 2 + (curseur.clientWidth - poignee) * curseur.value / 100;
  texte.style.transform = `scaleX(${fin / texte.offsetWidth})`;
};
curseur.addEventListener('input', etirer);
addEventListener('resize', etirer);
document.fonts.ready.then(etirer);
