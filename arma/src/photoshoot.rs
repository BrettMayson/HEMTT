use arma_rs::{Context, Group};
use hemtt_common::arma::control::fromarma::{Message, Photoshoot};

use crate::send;

pub fn group() -> Group {
    Group::new()
        .group(
            "items",
            Group::new()
                .command("ready", |ctx: Context| {
                    send(&ctx, Message::Photoshoot(Photoshoot::ItemsReady));
                })
                .command("weapon", |ctx: Context, class: String| {
                    send(&ctx, Message::Photoshoot(Photoshoot::Weapon(class)));
                })
                .command("weapon_unsupported", |ctx: Context, class: String| {
                    send(
                        &ctx,
                        Message::Photoshoot(Photoshoot::WeaponUnsupported(class)),
                    );
                })
                .command("vehicle", |ctx: Context, class: String| {
                    send(&ctx, Message::Photoshoot(Photoshoot::Vehicle(class)));
                })
                .command("vehicle_unsupported", |ctx: Context, class: String| {
                    send(
                        &ctx,
                        Message::Photoshoot(Photoshoot::VehicleUnsupported(class)),
                    );
                }),
        )
        .group(
            "previews",
            Group::new()
                .command("ready", |ctx: Context| {
                    send(&ctx, Message::Photoshoot(Photoshoot::PreviewsReady));
                })
                .command("done", |ctx: Context| {
                    send(&ctx, Message::Photoshoot(Photoshoot::PreviewsDone));
                }),
        )
}
