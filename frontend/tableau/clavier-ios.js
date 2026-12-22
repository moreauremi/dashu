// Clavier iOS : Excalidraw redonne le focus à sa zone de texte déjà active, hors du geste,
// et WebKit n'ouvre alors pas le clavier (excalidraw#12917). À retirer quand c'est corrigé chez eux.
const focusNatif = HTMLElement.prototype.focus;
HTMLTextAreaElement.prototype.focus = function (options) {
  if (this.classList.contains("excalidraw-wysiwyg") && document.activeElement === this) return;
  focusNatif.call(this, options);
};
