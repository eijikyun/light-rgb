//! Voz de la mascota: sintetizador de Windows y reproducción de audio de la API.

#[cfg(windows)]
mod imp {
    use anyhow::{Context, Result};
    use std::sync::Mutex;
    use windows::Media::Core::MediaSource;
    use windows::Media::Playback::{MediaPlaybackState, MediaPlayer};
    use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceInformation};
    use windows::Storage::Streams::{DataWriter, IRandomAccessStream, InMemoryRandomAccessStream};
    use windows::core::{HSTRING, Interface};

    #[derive(Default)]
    pub struct Tts {
        /// Se conserva mientras suena; al reemplazarlo se corta la frase anterior.
        player: Mutex<Option<MediaPlayer>>,
    }

    fn all_voices() -> Vec<(VoiceInformation, String, String)> {
        let Ok(list) = SpeechSynthesizer::AllVoices() else {
            return Vec::new();
        };
        list.into_iter()
            .filter_map(|v| {
                let name = v.DisplayName().ok()?.to_string();
                let lang = v.Language().ok()?.to_string();
                Some((v, name, lang))
            })
            .collect()
    }

    /// Voces instaladas como `(nombre, idioma)`, primero las de español.
    pub fn list_voices() -> Vec<(String, String)> {
        let mut out: Vec<_> = all_voices().into_iter().map(|(_, n, l)| (n, l)).collect();
        out.sort_by_key(|(n, l)| (!l.to_lowercase().starts_with("es"), n.clone()));
        out
    }

    impl Tts {
        pub fn playing(&self) -> bool {
            let player = self.player.lock().unwrap();
            let state = player.as_ref().and_then(|p| p.PlaybackSession().ok()?.PlaybackState().ok());
            matches!(state, Some(MediaPlaybackState::Playing | MediaPlaybackState::Opening | MediaPlaybackState::Buffering))
        }

        fn play(&self, stream: &IRandomAccessStream, mime: &HSTRING) -> Result<()> {
            let source = MediaSource::CreateFromStream(stream, mime)?;
            let player = MediaPlayer::new()?;
            player.SetSource(&source)?;
            let mut slot = self.player.lock().unwrap();
            if let Some(old) = slot.take() {
                let _ = old.Close();
            }
            player.Play()?;
            *slot = Some(player);
            Ok(())
        }

        pub fn play_bytes(&self, bytes: &[u8], mime: &str) -> Result<()> {
            let stream = InMemoryRandomAccessStream::new()?;
            let writer = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
            writer.WriteBytes(bytes)?;
            writer.StoreAsync()?.join()?;
            writer.DetachStream()?;
            self.play(&stream.cast()?, &HSTRING::from(mime))
        }

        pub fn speak_windows(&self, text: &str, voice: &str, rate: f32, pitch: f32) -> Result<()> {
            let synth = SpeechSynthesizer::new()?;
            let voices = all_voices();
            let voice = voice.trim();
            // Los perfiles antiguos guardaban "Microsoft Sabina - Spanish (Mexico)".
            let chosen = voices
                .iter()
                .find(|(_, n, _)| !voice.is_empty() && voice.starts_with(n.as_str()))
                .or_else(|| voices.iter().find(|(_, _, l)| l.to_lowercase().starts_with("es")));
            if let Some((v, _, _)) = chosen {
                synth.SetVoice(v)?;
            }
            let opts = synth.Options()?;
            opts.SetSpeakingRate(rate.clamp(0.5, 3.0) as f64)?;
            opts.SetAudioPitch(pitch.clamp(0.0, 2.0) as f64)?;
            let stream = synth
                .SynthesizeTextToStreamAsync(&HSTRING::from(text))?
                .join()
                .context("Windows no pudo generar la voz")?;
            let mime = stream.ContentType()?;
            self.play(&stream.cast()?, &mime)
        }
    }

    #[cfg(test)]
    mod tests {
        /// Reproduce medio segundo de silencio y comprueba que avanza.
        #[test]
        #[ignore = "necesita una salida de audio"]
        fn reproduce_audio() {
            let data = vec![0u8; 8000 * 2 * 2];
            let mut wav = b"RIFF".to_vec();
            wav.extend((36 + data.len() as u32).to_le_bytes());
            wav.extend(b"WAVEfmt ");
            wav.extend(16u32.to_le_bytes());
            for v in [1u16, 1] {
                wav.extend(v.to_le_bytes());
            }
            wav.extend(8000u32.to_le_bytes());
            wav.extend(16000u32.to_le_bytes());
            for v in [2u16, 16] {
                wav.extend(v.to_le_bytes());
            }
            wav.extend(b"data");
            wav.extend((data.len() as u32).to_le_bytes());
            wav.extend(data);
            let tts = super::Tts::default();
            tts.play_bytes(&wav, "audio/wav").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1200));
            let player = tts.player.lock().unwrap();
            let pos = player.as_ref().unwrap().PlaybackSession().unwrap().Position().unwrap();
            assert!(pos.Duration > 0, "no avanza");
        }

        #[test]
        fn windows_genera_audio() {
            let synth = super::SpeechSynthesizer::new().unwrap();
            let s = synth
                .SynthesizeTextToStreamAsync(&super::HSTRING::from("hola"))
                .unwrap()
                .join()
                .unwrap();
            assert!(s.Size().unwrap() > 1000);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use anyhow::{Result, bail};

    #[derive(Default)]
    pub struct Tts;

    pub fn list_voices() -> Vec<(String, String)> {
        Vec::new()
    }

    impl Tts {
        pub fn playing(&self) -> bool {
            false
        }
        pub fn play_bytes(&self, _: &[u8], _: &str) -> Result<()> {
            bail!("La voz solo está disponible en Windows")
        }
        pub fn speak_windows(&self, _: &str, _: &str, _: f32, _: f32) -> Result<()> {
            bail!("La voz solo está disponible en Windows")
        }
    }
}

pub use imp::*;
