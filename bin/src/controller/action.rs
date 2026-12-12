use hemtt_common::arma::control::{fromarma, toarma};

use crate::context::Context;

use super::profile::AutotestMission;

pub trait Action {
    /// The missions this action needs Arma to run, as `(name, mission)`
    fn missions(&self, ctx: &Context) -> Vec<(String, AutotestMission)>;
    /// Handle a message from one of this action's missions, returning messages to send back
    fn incoming(&self, ctx: &Context, msg: fromarma::Message) -> Vec<toarma::Message>;
    /// Called periodically while connected, returning messages to send to Arma
    fn outgoing(&self, _ctx: &Context) -> Vec<toarma::Message> {
        Vec::new()
    }
    /// Whether the action has finished its work
    ///
    /// Once every action has finished, the controller closes Arma.
    /// Actions that return `false` rely on their missions ending, which closes Arma
    fn finished(&self) -> bool {
        false
    }
}
