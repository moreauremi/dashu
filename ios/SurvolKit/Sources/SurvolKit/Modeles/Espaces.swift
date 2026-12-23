// Espaces, réglages, Accueil et profil : `/spaces`, `/settings` (src/api/espaces.rs), `/moi` (lot S2).

import Foundation

public struct Espace: Codable, Sendable, Hashable, Identifiable {
    public var id: String { slug }
    public let slug: String
    public var name: String
    public var color: String
    public var icon: String
    /// Sans `space`, tâches, notes et agenda incluent les espaces archivés : l'app les filtre avec ce champ.
    public var archived: Bool
    /// Faux pour un espace rejoint.
    public var mine: Bool
    public var auto_mp4: Bool
    public var auto_heic_jpeg: Bool
}

public struct Reglages: Codable, Sendable, Hashable {
    public var email: String
    public var first_name: String
    public var last_name: String
    public var has_avatar: Bool
    /// `dark`, `light` ou `system`.
    public var theme: String
    public var ui_size: String
    public var sidebar_floating: Bool
    /// Raccourcis de la barre du téléphone (4 au plus).
    public var mobile_tabs: [String]
    public var moment_space: String?
    public var reduce_motion: Bool
    public var launch_screen: Bool
    public var note_width: String
    public var note_font: String
    public var spellcheck: Bool
    /// `now`, `midnight` ou `never`.
    public var done_tasks: String
    /// `auto`, `5` ou `7`.
    public var calendar_week: String
    public var calendar_start_hour: Int?
    public var calendar_end_hour: Int?
    public var trash_days: Int
}

public struct ElementWidget: Codable, Sendable, Hashable {
    public let widget: String
    public let title: String
    public let w: Int
    public let h: Int
}

/// `GET /spaces/{slug}/dashboard`. L'app montre `calendar`, `courses`, `month`, `tasks`, `notes`, `files`.
public struct TableauDeBord: Codable, Sendable, Hashable {
    public let space: String
    public var layout: String
    public var widgets: [ElementWidget]
    public var available: [String]
}

/// `GET /moi` (lot S2).
public struct Moi: Codable, Sendable, Hashable {
    public let id: Int
    public var email: String
    public var nom: String
    public var ecole: String?
    public var lecture_seule: Bool
    public var message: String?
    public var modules_coupes: [String]
    /// Version minimale de l'app, par exemple « 1.0 » (voir `VersionApp`).
    public var version_min: String
    /// `POST /tasks` connaît `key`. Absent d'un serveur plus ancien : à lire comme faux.
    public var task_keys: Bool?
    /// `POST /notes` aussi.
    public var note_keys: Bool?
}
