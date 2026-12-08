//! Phase « service » : les runs, la sortie des agents.
//!
//! Contiendra la réception multipart (50 Mio au plus), l'extraction du
//! rapport final et des captures, le rangement sous
//! `runs/<AAAA-MM-JJ>/<HHMMSS>-<agent>/` et la rétention (90 jours, 10 Gio).
