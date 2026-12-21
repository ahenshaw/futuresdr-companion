//! FutureSDR blocks that the companion uses in place of the stock ones.
//!
//! [`Throttle`] holds a stream to real time like `futuresdr::blocks::Throttle`
//! does, but it releases samples in chunks. The stock block passes along
//! whatever is due each time it is woken. On a fast chain that is a few
//! samples at a time, and the wakeups never stop: pacing 4 MS/s took about
//! four cores. This one waits until a chunk is due and sleeps on a timer in
//! between, so it costs about what GNU Radio's throttle does.

#![forbid(unsafe_code)]

use std::pin::Pin;
use std::time::{Duration, Instant};

use futuresdr::runtime::Timer;
use futuresdr::runtime::dev::prelude::*;

/// How much a [`Throttle`] releases at once, as time at its rate.
pub const CHUNK: Duration = Duration::from_millis(10);

/// Limits a stream to a sample rate, releasing [`CHUNK`]s at a time.
///
/// # Stream Inputs
///
/// `input`: Input samples.
///
/// # Stream Outputs
///
/// `output`: The same samples, no faster than the rate.
///
/// # Usage
/// ```
/// use fsdr_blocks::Throttle;
///
/// let throttle = Throttle::<f32>::new(48_000.0);
/// ```
#[derive(Block)]
pub struct Throttle<
    T: CpuSample,
    I: CpuBufferReader<Item = T> = DefaultCpuReader<T>,
    O: CpuBufferWriter<Item = T> = DefaultCpuWriter<T>,
> {
    #[input]
    input: I,
    #[output]
    output: O,
    rate: f64,
    /// Samples in one chunk.
    chunk: u64,
    start: Instant,
    /// Samples released since `start`.
    sent: u64,
    timer: Option<Timer>,
}

impl<T, I, O> Throttle<T, I, O>
where
    T: CpuSample,
    I: CpuBufferReader<Item = T>,
    O: CpuBufferWriter<Item = T>,
{
    /// A throttle to `rate` samples a second.
    pub fn new(rate: f64) -> Self {
        Self {
            input: I::default(),
            output: O::default(),
            rate,
            chunk: (rate * CHUNK.as_secs_f64()).ceil().max(1.0) as u64,
            start: Instant::now(),
            sent: 0,
            timer: None,
        }
    }
}

#[doc(hidden)]
impl<T, I, O> Kernel for Throttle<T, I, O>
where
    T: CpuSample,
    I: CpuBufferReader<Item = T>,
    O: CpuBufferWriter<Item = T>,
{
    type BlockOn = Timer;

    fn block_on(&mut self) -> Option<Pin<&mut Timer>> {
        self.timer.as_mut().map(Pin::new)
    }

    async fn work(
        &mut self,
        io: &mut WorkIo,
        _mo: &mut MessageOutputs,
        _meta: &BlockMeta,
    ) -> Result<()> {
        let i = self.input.slice();
        let o = self.output.slice();
        let available = i.len();

        let elapsed = self.start.elapsed().as_secs_f64();
        let due = ((elapsed * self.rate) as u64).saturating_sub(self.sent);
        let n = due.min(available as u64).min(o.len() as u64) as usize;

        // Release a whole chunk once one is due. Release less than is due only
        // when a buffer is the limit: the stream is already behind, or it is
        // ending, and holding back would only make it later.
        let moved = if n > 0 && (due >= self.chunk || (n as u64) < due) {
            o[..n].copy_from_slice(&i[..n]);
            self.input.consume(n);
            self.output.produce(n);
            self.sent += n as u64;
            n
        } else {
            0
        };

        if self.input.finished() && moved == available {
            io.finished = true;
        }

        // Sleep until the next chunk is due. If it is due already, the block is
        // waiting on a buffer, and the buffer's notification will wake it.
        let next = (self.sent + self.chunk) as f64 / self.rate - elapsed;
        self.timer = (next > 0.0).then(|| Timer::after(Duration::from_secs_f64(next)));

        Ok(())
    }

    async fn init(&mut self, _mo: &mut MessageOutputs, _meta: &BlockMeta) -> Result<()> {
        self.start = Instant::now();
        self.sent = 0;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futuresdr::blocks::{VectorSink, VectorSource};

    #[test]
    fn passes_every_sample_in_order_at_the_rate() -> Result<()> {
        let items: Vec<u32> = (0..50_000).collect();
        let rate = 200_000.0;

        let mut fg = Flowgraph::new();
        let src = VectorSource::<u32>::new(items.clone());
        let throttle = Throttle::<u32>::new(rate);
        let sink = VectorSink::<u32>::new(items.len());
        connect!(fg, src > throttle > sink);

        let begun = Instant::now();
        let fg = Runtime::new().run(fg)?;
        let took = begun.elapsed().as_secs_f64();

        let sink = fg.block(&sink)?;
        assert_eq!(sink.items(), &items[..]);
        let expected = items.len() as f64 / rate;
        assert!(took >= expected * 0.95, "took {took} s, expected {expected} s");
        assert!(took < expected + 0.2, "took {took} s, expected {expected} s");
        Ok(())
    }
}
