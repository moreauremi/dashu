//! Écrivain ZIP au fil de l'eau, pour l'export des données (SPEC, « Réglages
//! en menus », lot 6). Sans dépendance : le format est simple quand on ne
//! compresse rien.
//!
//! * Entrées **stockées** (méthode 0) : photos, vidéos et PDF sont déjà
//!   compressés, et dashu reste léger.
//! * Chaque entrée est écrite d'un trait, sans revenir en arrière : l'en-tête
//!   local annonce un **descripteur de données** (bit 3), écrit après le
//!   contenu avec sa somme CRC-32 et sa taille. La sortie n'a donc pas besoin
//!   d'être relue ni déplacée (une réponse HTTP, par exemple).
//! * Tout est en **ZIP64** (champs de 8 octets) : un compte peut dépasser
//!   4 Go. Info-ZIP, Python, macOS et Windows le lisent.
//! * Noms en UTF-8 (bit 11), chemins séparés par `/`.

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Version 4.5 : ZIP64.
const VERSION: u16 = 45;
/// Bit 3 (descripteur de données) et bit 11 (noms en UTF-8).
const FLAGS: u16 = 0x0808;
const ZIP64_TAG: u16 = 0x0001;

/// Une entrée déjà écrite, pour le répertoire central.
struct Written {
    name: Vec<u8>,
    crc: u32,
    size: u64,
    offset: u64,
    time: u16,
    date: u16,
}

pub struct ZipWriter<W> {
    out: W,
    /// Octets déjà écrits : la position de la prochaine écriture.
    offset: u64,
    entries: Vec<Written>,
}

impl<W: AsyncWrite + Unpin> ZipWriter<W> {
    pub fn new(out: W) -> Self {
        ZipWriter {
            out,
            offset: 0,
            entries: Vec::new(),
        }
    }

    async fn put(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.out.write_all(bytes).await?;
        self.offset += bytes.len() as u64;
        Ok(())
    }

    /// Ajoute une entrée dont le contenu est en mémoire.
    pub async fn add_bytes(
        &mut self,
        name: &str,
        modified: (u16, u16),
        data: &[u8],
    ) -> std::io::Result<()> {
        self.add_reader(name, modified, data).await
    }

    /// Ajoute une entrée en lisant `reader` jusqu'au bout, par morceaux de
    /// 64 Kio. `modified` : heure et date au format DOS (voir [`dos_time`]).
    pub async fn add_reader<R: AsyncRead + Unpin>(
        &mut self,
        name: &str,
        (time, date): (u16, u16),
        mut reader: R,
    ) -> std::io::Result<()> {
        let name = name.as_bytes().to_vec();
        let offset = self.offset;

        // En-tête local : tailles et CRC inconnus (0), donnés par le
        // descripteur ; le champ ZIP64 (à zéro) annonce un descripteur de 8
        // octets par taille.
        let mut header = Vec::with_capacity(30 + name.len() + 20);
        header.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        header.extend_from_slice(&VERSION.to_le_bytes());
        header.extend_from_slice(&FLAGS.to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes()); // stockée
        header.extend_from_slice(&time.to_le_bytes());
        header.extend_from_slice(&date.to_le_bytes());
        header.extend_from_slice(&0u32.to_le_bytes()); // CRC
        header.extend_from_slice(&u32::MAX.to_le_bytes()); // taille : ZIP64
        header.extend_from_slice(&u32::MAX.to_le_bytes());
        header.extend_from_slice(&(name.len() as u16).to_le_bytes());
        header.extend_from_slice(&20u16.to_le_bytes()); // champ supplémentaire
        header.extend_from_slice(&name);
        header.extend_from_slice(&ZIP64_TAG.to_le_bytes());
        header.extend_from_slice(&16u16.to_le_bytes());
        header.extend_from_slice(&0u64.to_le_bytes());
        header.extend_from_slice(&0u64.to_le_bytes());
        self.put(&header).await?;

        let mut crc = Crc32::new();
        let mut size = 0u64;
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let n = reader.read(&mut buffer).await?;
            if n == 0 {
                break;
            }
            crc.update(&buffer[..n]);
            size += n as u64;
            self.put(&buffer[..n]).await?;
        }
        let crc = crc.finish();

        let mut descriptor = Vec::with_capacity(24);
        descriptor.extend_from_slice(&0x0807_4b50u32.to_le_bytes());
        descriptor.extend_from_slice(&crc.to_le_bytes());
        descriptor.extend_from_slice(&size.to_le_bytes()); // compressée
        descriptor.extend_from_slice(&size.to_le_bytes()); // réelle
        self.put(&descriptor).await?;

        self.entries.push(Written {
            name,
            crc,
            size,
            offset,
            time,
            date,
        });
        Ok(())
    }

    /// Écrit le répertoire central et la fin d'archive. Rend la sortie.
    pub async fn finish(mut self) -> std::io::Result<W> {
        let central_start = self.offset;
        let entries = std::mem::take(&mut self.entries);
        for entry in &entries {
            let mut record = Vec::with_capacity(46 + entry.name.len() + 28);
            record.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            record.extend_from_slice(&((3u16 << 8) | VERSION).to_le_bytes()); // Unix
            record.extend_from_slice(&VERSION.to_le_bytes());
            record.extend_from_slice(&FLAGS.to_le_bytes());
            record.extend_from_slice(&0u16.to_le_bytes());
            record.extend_from_slice(&entry.time.to_le_bytes());
            record.extend_from_slice(&entry.date.to_le_bytes());
            record.extend_from_slice(&entry.crc.to_le_bytes());
            record.extend_from_slice(&u32::MAX.to_le_bytes());
            record.extend_from_slice(&u32::MAX.to_le_bytes());
            record.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
            record.extend_from_slice(&28u16.to_le_bytes());
            record.extend_from_slice(&0u16.to_le_bytes()); // commentaire
            record.extend_from_slice(&0u16.to_le_bytes()); // disque
            record.extend_from_slice(&0u16.to_le_bytes()); // attributs internes
            record.extend_from_slice(&(0o100_644u32 << 16).to_le_bytes()); // -rw-r--r--
            record.extend_from_slice(&u32::MAX.to_le_bytes()); // position : ZIP64
            record.extend_from_slice(&entry.name);
            record.extend_from_slice(&ZIP64_TAG.to_le_bytes());
            record.extend_from_slice(&24u16.to_le_bytes());
            record.extend_from_slice(&entry.size.to_le_bytes());
            record.extend_from_slice(&entry.size.to_le_bytes());
            record.extend_from_slice(&entry.offset.to_le_bytes());
            self.put(&record).await?;
        }
        let central_size = self.offset - central_start;
        let count = entries.len() as u64;

        let zip64_end = self.offset;
        let mut end = Vec::with_capacity(56 + 20 + 22);
        // Fin du répertoire central, version ZIP64.
        end.extend_from_slice(&0x0606_4b50u32.to_le_bytes());
        end.extend_from_slice(&44u64.to_le_bytes());
        end.extend_from_slice(&((3u16 << 8) | VERSION).to_le_bytes());
        end.extend_from_slice(&VERSION.to_le_bytes());
        end.extend_from_slice(&0u32.to_le_bytes());
        end.extend_from_slice(&0u32.to_le_bytes());
        end.extend_from_slice(&count.to_le_bytes());
        end.extend_from_slice(&count.to_le_bytes());
        end.extend_from_slice(&central_size.to_le_bytes());
        end.extend_from_slice(&central_start.to_le_bytes());
        // Où la trouver.
        end.extend_from_slice(&0x0706_4b50u32.to_le_bytes());
        end.extend_from_slice(&0u32.to_le_bytes());
        end.extend_from_slice(&zip64_end.to_le_bytes());
        end.extend_from_slice(&1u32.to_le_bytes());
        // Fin classique, qui renvoie au ZIP64.
        end.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        end.extend_from_slice(&0u16.to_le_bytes());
        end.extend_from_slice(&0u16.to_le_bytes());
        end.extend_from_slice(&u16::MAX.to_le_bytes());
        end.extend_from_slice(&u16::MAX.to_le_bytes());
        end.extend_from_slice(&u32::MAX.to_le_bytes());
        end.extend_from_slice(&u32::MAX.to_le_bytes());
        end.extend_from_slice(&0u16.to_le_bytes());
        self.put(&end).await?;
        self.out.flush().await?;
        Ok(self.out)
    }
}

/// Heure et date au format DOS, depuis une date et heure locales. Avant 1980
/// (le début du format) : le 1er janvier 1980.
pub fn dos_time(local: chrono::NaiveDateTime) -> (u16, u16) {
    use chrono::{Datelike, Timelike};
    if local.year() < 1980 {
        return (0, (1 << 5) | 1);
    }
    let time = (local.hour() << 11) | (local.minute() << 5) | (local.second() / 2);
    let date = ((local.year().min(2107) as u32 - 1980) << 9) | (local.month() << 5) | local.day();
    (time as u16, date as u16)
}

/// CRC-32 (IEEE 802.3, celui du ZIP), par table.
struct Crc32(u32);

const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

impl Crc32 {
    fn new() -> Self {
        Crc32(0xFFFF_FFFF)
    }

    fn update(&mut self, bytes: &[u8]) {
        let mut c = self.0;
        for &b in bytes {
            c = CRC_TABLE[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
        }
        self.0 = c;
    }

    fn finish(&self) -> u32 {
        self.0 ^ 0xFFFF_FFFF
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_connu() {
        // Valeur de référence du CRC-32 : « 123456789 » -> CBF43926.
        let mut crc = Crc32::new();
        crc.update(b"123456789");
        assert_eq!(crc.finish(), 0xCBF4_3926);
        let mut crc = Crc32::new();
        crc.update(b"1234");
        crc.update(b"56789");
        assert_eq!(crc.finish(), 0xCBF4_3926, "par morceaux");
        assert_eq!(Crc32::new().finish(), 0);
    }

    #[test]
    fn heure_dos() {
        let at = chrono::NaiveDate::from_ymd_opt(2026, 12, 4)
            .unwrap()
            .and_hms_opt(14, 3, 30)
            .unwrap();
        let (time, date) = dos_time(at);
        assert_eq!(time, (14 << 11) | (3 << 5) | 15);
        assert_eq!(date, (46 << 9) | (12 << 5) | 4);
        let old = chrono::NaiveDate::from_ymd_opt(1970, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        assert_eq!(dos_time(old), (0, (1 << 5) | 1));
    }

    #[tokio::test]
    async fn une_entree_plus_grosse_que_le_tampon() {
        // 200 000 octets : plusieurs lectures de 64 Kio, un seul CRC.
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let mut zip = ZipWriter::new(Vec::new());
        zip.add_reader("gros.bin", (0, 33), data.as_slice())
            .await
            .unwrap();
        let bytes = zip.finish().await.unwrap();
        let header = 30 + "gros.bin".len() + 20;
        assert_eq!(&bytes[header..header + data.len()], data.as_slice());
        let descriptor = header + data.len();
        assert_eq!(
            &bytes[descriptor..descriptor + 4],
            &[0x50, 0x4b, 0x07, 0x08]
        );
        let mut crc = Crc32::new();
        crc.update(&data);
        let read = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        assert_eq!(
            u32::from_le_bytes(bytes[descriptor + 4..descriptor + 8].try_into().unwrap()),
            crc.finish()
        );
        assert_eq!(read(descriptor + 8), 200_000);
        assert_eq!(read(descriptor + 16), 200_000);
    }

    #[tokio::test]
    async fn structure_de_l_archive() {
        let mut zip = ZipWriter::new(Vec::new());
        zip.add_bytes("a.txt", (0, 33), b"bonjour").await.unwrap();
        zip.add_bytes("dossier/é.md", (0, 33), b"").await.unwrap();
        let bytes = zip.finish().await.unwrap();
        // Signatures aux bons endroits : en-tête local au début, fin
        // classique à 22 octets de la fin.
        assert_eq!(&bytes[..4], &[0x50, 0x4b, 0x03, 0x04]);
        let end = bytes.len() - 22;
        assert_eq!(&bytes[end..end + 4], &[0x50, 0x4b, 0x05, 0x06]);
        // Le localisateur ZIP64 juste avant, qui pointe sur la fin ZIP64.
        let locator = end - 20;
        assert_eq!(&bytes[locator..locator + 4], &[0x50, 0x4b, 0x06, 0x07]);
        let at = u64::from_le_bytes(bytes[locator + 8..locator + 16].try_into().unwrap()) as usize;
        assert_eq!(&bytes[at..at + 4], &[0x50, 0x4b, 0x06, 0x06]);
        let count = u64::from_le_bytes(bytes[at + 32..at + 40].try_into().unwrap());
        assert_eq!(count, 2);
        // Le contenu est là, tel quel.
        assert!(bytes.windows(7).any(|w| w == b"bonjour"));
        assert!(
            bytes
                .windows("dossier/é.md".len())
                .any(|w| w == "dossier/é.md".as_bytes())
        );
    }
}
