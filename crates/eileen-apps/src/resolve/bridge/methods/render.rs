//! The methods about renders. [`crate::render::RenderWatch`] says when to ask, and reads a
//! render's end from the answers.

use serde::Deserialize;

use super::{BadArgument, Method, SECOND_NS};

/// The longest id of a render job; Resolve's have 36 characters.
const MAX_JOB_LEN: usize = 64;

/// Whether this can be the id of a render job: printable ASCII characters, and not too many.
pub(crate) fn is_job(id: &str) -> bool {
    (1..=MAX_JOB_LEN).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_graphic())
}

asks! {
    /// Asks what Resolve is rendering.
    IsRendering("is_rendering") -> Rendering;
}

/// What `is_rendering` gives.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Rendering {
    /// Whether it is rendering anything.
    pub rendering: bool,
    /// The job that it is at. Resolve shows that only through the time that a job has left, which
    /// it does not have at first.
    pub render_job: Option<String>,
}

impl Rendering {
    /// The job that it is at, if it renders and shows which one.
    #[must_use]
    pub fn job(&self) -> Option<&str> {
        self.render_job.as_deref().filter(|_| self.rendering)
    }
}

/// Queues a render and starts it, and nothing else of the queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderStart {
    /// The render preset, which says the folder.
    pub preset: String,
    /// The name of the file, to which Resolve adds the extension.
    pub file_name: String,
    /// Whether it may take the place of a file that is there, which Resolve does not ask.
    pub overwrite: bool,
}

impl Method for RenderStart {
    const NAME: &'static str = "render_start";
    const TIME_NS: u64 = 30 * SECOND_NS;
    type Reply = Render;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        // One that is nothing but dots would seem to be in the name of every file.
        let dots = self.file_name.chars().all(|c| c == '.');
        if dots || self.file_name.contains(['/', '\\', ':']) {
            return Err(BadArgument::FileName);
        }
        Ok(vec![self.preset.clone(), self.file_name.clone(), self.overwrite.to_string()])
    }

    /// Resolve can leave a job in its queue without a word, or render it to a name of its own.
    fn is_so(&self, reply: &Render) -> bool {
        let file = reply.file.as_deref().unwrap_or_default();
        let file = file.rsplit(['/', '\\']).next().unwrap_or_default();
        // At 100 percent it was begun, whether a time shows or not.
        let begun = reply.state(false) != RenderState::Idle;
        begun && is_job(&reply.job) && file.contains(&self.file_name)
    }
}

/// Reads how far a render is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderStatus {
    /// The job.
    pub render_job: String,
}

impl Method for RenderStatus {
    const NAME: &'static str = "render_status";
    type Reply = Render;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        Ok(vec![self.render_job.clone()])
    }

    fn is_so(&self, reply: &Render) -> bool {
        reply.job == self.render_job
    }
}

/// How far a render is.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Render {
    /// The job.
    #[serde(rename = "render_job")]
    pub job: String,
    /// The file that it writes, with its folder.
    pub file: Option<String>,
    /// `CompletionPercentage`, which a job may not have before it begins.
    pub pct: Option<f64>,
    /// Resolve's words for what went wrong.
    pub error: Option<String>,
    /// `TimeTakenToRenderInMs`, which a job has once it is done.
    pub took_ms: Option<f64>,
    /// What Resolve was at just before it gave the numbers above. Had it been asked after them, a
    /// render that ended in between would look like one that was stopped.
    pub at: Rendering,
}

/// The state of a render job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderState {
    /// Resolve is at it. At 100 percent it still closes the file.
    Running,
    /// Resolve renders and does not show what, so it may be at this one.
    Unclear,
    /// Done, and its file is written.
    Complete,
    /// Stopped by an error.
    Failed,
    /// Not done, and Resolve is not at it: it was stopped, or its turn has not come.
    Idle,
}

impl Render {
    /// The state of the job. Resolve's own word for it is in the language of its windows, so
    /// this goes by the numbers and by the job that Resolve is at.
    ///
    /// Of a Resolve that `shows_times`, a job at 100 percent without the time that it took was
    /// stopped while its file was being closed.
    #[must_use]
    pub fn state(&self, shows_times: bool) -> RenderState {
        let full = self.pct.is_some_and(|pct| pct >= 100.0);
        let done = full && self.took_ms.is_some();
        if self.at.job() == Some(self.job.as_str()) {
            // If that is over by now, the next look says so.
            RenderState::Running
        } else if self.error.as_ref().is_some_and(|error| !error.is_empty()) {
            RenderState::Failed
        } else if self.at.rendering && self.at.job().is_none() && !done {
            // No job has a time left while its file is closed. One that has just begun has none
            // either, but soon will.
            if full && shows_times { RenderState::Running } else { RenderState::Unclear }
        } else if done || (full && !shows_times) {
            RenderState::Complete
        } else {
            RenderState::Idle
        }
    }

    /// Whether a time shows, which tells that this Resolve has them: the time that a job has left
    /// while it is rendered, and the time that it took.
    #[must_use]
    pub const fn shows_times(&self) -> bool {
        self.took_ms.is_some() || self.at.render_job.is_some()
    }

    /// Percent done, rounded down.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value lies from 0 to 100"
    )]
    pub fn percent(&self) -> u8 {
        self.pct.unwrap_or_default().clamp(0.0, 100.0) as u8
    }
}

#[cfg(test)]
mod tests;
