// À la place du découpeur de polices d'Excalidraw (subset-shared et
// subset-worker, 1,8 Mo de WebAssembly que la CSP refuse) : l'export en image
// emporte la police entière. Mêmes noms exportés que ces deux fichiers.
export const Commands = { Subset: "SUBSET" };
export const WorkerUrl = undefined;
export const toBase64 = (police) =>
  new Promise((ok, non) => {
    const lecteur = new FileReader();
    lecteur.onload = () => ok(lecteur.result);
    lecteur.onerror = () => non(lecteur.error);
    lecteur.readAsDataURL(new Blob([police], { type: "font/woff2" }));
  });
export const subsetToBinary = async (police) => police;
export const subsetToBase64 = toBase64;
