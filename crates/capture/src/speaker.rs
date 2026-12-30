use recorder_words as words;
use std::collections::VecDeque;

use recorder_core::player::Speaker;
use recorder_core::recorder::CaptureError;
use recorder_core::time::SAMPLE_RATE;
use wasapi::{AudioClient, AudioRenderClient, Direction, SampleType, StreamMode, WaveFormat};

use super::{BUFFER_HNS, Explain, device_client, devices};

const CHANNELS: usize = 2;

struct Playing {
    client: AudioClient,
    render: AudioRenderClient,
    bytes: VecDeque<u8>,
}

pub fn speaker() -> Result<Box<dyn Speaker>, CaptureError> {
    let device = devices()?
        .get_default_device(Direction::Render)
        .explain(words::NO_OUTPUT)?;
    let mut client = device_client(&device)?;
    let rate = SAMPLE_RATE as usize;
    let format = WaveFormat::new(32, 32, SampleType::Float, rate, CHANNELS, None);
    let mode = StreamMode::PollingShared {
        autoconvert: true,
        buffer_duration_hns: BUFFER_HNS,
    };
    client
        .initialize_client(&format, Direction::Render, mode, None)
        .explain(words::CANNOT_PLAY)?;
    let render = client.get_audiorenderclient().explain(words::CANNOT_PLAY)?;
    client.start_stream().explain(words::CANNOT_PLAY)?;
    Ok(Box::new(Playing {
        client,
        render,
        bytes: VecDeque::new(),
    }))
}

impl Speaker for Playing {
    fn room(&mut self) -> Result<usize, CaptureError> {
        let room = self.client.get_available_space_in_frames();
        Ok(room.explain(words::CANNOT_PLAY)? as usize)
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), CaptureError> {
        self.bytes
            .extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
        self.render
            .write_to_device_from_deque(samples.len() / CHANNELS, &mut self.bytes, None)
            .explain(words::CANNOT_PLAY)
    }

    fn waiting(&mut self) -> Result<usize, CaptureError> {
        Ok(self
            .client
            .get_current_padding()
            .explain(words::CANNOT_PLAY)? as usize)
    }

    fn clear(&mut self) -> Result<(), CaptureError> {
        self.client.stop_stream().explain(words::CANNOT_PLAY)?;
        self.client.reset_stream().explain(words::CANNOT_PLAY)?;
        self.client.start_stream().explain(words::CANNOT_PLAY)
    }

    fn pause(&mut self, paused: bool) -> Result<(), CaptureError> {
        if paused {
            self.client.stop_stream().explain(words::CANNOT_PLAY)
        } else {
            self.client.start_stream().explain(words::CANNOT_PLAY)
        }
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.client.stop_stream().ok();
    }
}
