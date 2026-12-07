// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The MeshCore repeaters and sensors each radio follows the telemetry of:
//! asked to send it of their own accord, from firmware 1.19, and asked again
//! before they stop, and whenever the radio connects, as long as followed.
//! What they send is kept as a request of kind `telemetry`, `pushed`.

use crate::radios::{Change, LoginFailure, Radios};
use crate::store::Store;
use anyhow::Result;
use meshctl_api::{LinkState, RadioId, TelemetryWatch, TelemetryWatchChange, WatchState};
use meshctl_core::mesh::{self, Answer};
use meshctl_core::meshcore::{SUBSCRIBE_MAX_SECONDS, Watched};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::sync::broadcast::error::RecvError;

/// How often what is due is looked at.
const TICK: Duration = Duration::from_secs(5);

/// How often a MeshCore radio's own telemetry is read for its charts: as
/// often as a Meshtastic radio tells its own.
const OWN_TELEMETRY_EVERY: Duration = Duration::from_secs(60);
/// How long before a subscription runs out it is asked again.
const AHEAD: u64 = 5 * 60;
/// How long after an answer that did not come, or a login that failed, a
/// node is asked again.
const AGAIN: Duration = Duration::from_secs(10 * 60);
/// How long after a node said it has no region to send in it is asked
/// again: its admin may give it one meanwhile.
const AGAIN_NO_REGION: Duration = Duration::from_secs(60 * 60);
/// The longest a subscription's answer is waited for, beyond which it is
/// taken as none: the radio gives up on it sooner, as a request.
const ANSWER_WAIT: Duration = Duration::from_secs(120);

/// A node followed, and how it goes.
#[derive(Debug, Clone)]
struct Watching {
    watched: Watched,
    state: WatchState,
    until: Option<i64>,
    scope: Option<String>,
    /// When it is asked next; none while asking, or while the radio is not
    /// connected.
    next: Option<Instant>,
    /// The request asked, by its id, and when.
    asked: Option<(u32, Instant)>,
}

impl Watching {
    fn new(watched: Watched) -> Self {
        Self {
            watched,
            state: WatchState::Waiting,
            until: None,
            scope: None,
            next: None,
            asked: None,
        }
    }

    fn told(&self, node: u32) -> TelemetryWatch {
        TelemetryWatch {
            node,
            voltage: self.watched.voltage,
            temperature: self.watched.temperature,
            state: self.state,
            until: self.until,
            scope: self.scope.clone(),
        }
    }

    /// Asked again after a while, as it went now.
    fn again_in(&mut self, state: WatchState, wait: Duration) {
        self.state = state;
        self.until = None;
        self.asked = None;
        self.next = Some(Instant::now() + wait);
    }
}

/// Every node followed, by radio and node.
#[derive(Default)]
pub(crate) struct Watches(Mutex<HashMap<(RadioId, u32), Watching>>);

impl Watches {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(RadioId, u32), Watching>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Those kept, as meshctl starts: none asked yet.
    pub(crate) async fn load(&self, store: &Store, radios: &[RadioId]) -> Result<()> {
        let mut kept = Vec::new();
        for radio in radios {
            for (node, voltage, temperature) in store.telemetry_watches(*radio).await? {
                kept.push((
                    (*radio, node),
                    Watched {
                        voltage,
                        temperature,
                    },
                ));
            }
        }
        let mut map = self.lock();
        for (key, watched) in kept {
            map.insert(key, Watching::new(watched));
        }
        Ok(())
    }
}

impl Radios {
    /// How following a node's telemetry goes; none if it is not followed.
    pub fn telemetry_watch(
        &self,
        id: RadioId,
        node: u32,
    ) -> Result<Option<TelemetryWatch>, LoginFailure> {
        self.watch_mesh(id, node)?;
        Ok(self
            .watches
            .lock()
            .get(&(id, node))
            .map(|watching| watching.told(node)))
    }

    /// Follows a node's telemetry, or changes what of it is watched: kept,
    /// and asked of it at once if the radio is connected.
    pub async fn watch_telemetry(
        &self,
        id: RadioId,
        node: u32,
        change: TelemetryWatchChange,
    ) -> Result<TelemetryWatch, LoginFailure> {
        if !change.is_valid() {
            return Err(LoginFailure::Invalid);
        }
        self.watch_mesh(id, node)?;
        self.store
            .set_telemetry_watch(id, node, Some((change.voltage, change.temperature)))
            .await?;
        let watched = Watched {
            voltage: change.voltage,
            temperature: change.temperature,
        };
        let told = {
            let mut map = self.watches.lock();
            let watching = map
                .entry((id, node))
                .or_insert_with(|| Watching::new(watched));
            watching.watched = watched;
            // Asked again, with what is watched now, as soon as it can be.
            watching.state = WatchState::Waiting;
            watching.asked = None;
            watching.next = Some(Instant::now());
            watching.told(node)
        };
        self.tell(Change::TelemetryWatch(id, node, Some(told.clone())));
        Ok(told)
    }

    /// Stops following a node's telemetry: forgotten, and the node asked to
    /// stop sending it, if the radio is connected.
    pub async fn unwatch_telemetry(&self, id: RadioId, node: u32) -> Result<(), LoginFailure> {
        let mesh = self.watch_mesh(id, node)?;
        self.store.set_telemetry_watch(id, node, None).await?;
        let was = self.watches.lock().remove(&(id, node));
        if was.is_some() && self.link(id) == LinkState::Ready {
            tokio::spawn(async move {
                if let Err(error) = mesh.meshcore_unsubscribe(node).await {
                    tracing::debug!(radio = id, node, ?error, "not asked to stop sending");
                }
            });
        }
        self.tell(Change::TelemetryWatch(id, node, None));
        Ok(())
    }

    /// A MeshCore repeater or sensor the radio knows: its mesh, or why not.
    /// A room sends no telemetry of its own accord.
    fn watch_mesh(
        &self,
        id: RadioId,
        node: u32,
    ) -> Result<meshctl_core::radio::Mesh, LoginFailure> {
        let mesh = self.login_mesh(id, node)?;
        let room = mesh.read(|state| {
            state
                .nodes
                .get(&node)
                .and_then(|n| n.user.as_ref())
                .is_some_and(|u| u.role == "ROOM")
        });
        if room {
            return Err(LoginFailure::NoLogin);
        }
        Ok(mesh)
    }

    /// Asks a node followed to send its telemetry: logged in to first,
    /// unless it is, with the password kept.
    async fn follow(&self, id: RadioId, node: u32, watched: Watched) {
        let held = self
            .logins
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&(id, node));
        if !held && let Err(failure) = self.log_in_once(id, node, Instant::now()).await {
            tracing::debug!(
                radio = id,
                node,
                ?failure,
                "no login to follow its telemetry"
            );
            self.watch_went(id, node, None, |w| w.again_in(WatchState::NoLogin, AGAIN));
            return;
        }
        let Some(mesh) = self.mesh(id) else {
            return;
        };
        match mesh
            .meshcore_subscribe(node, SUBSCRIBE_MAX_SECONDS, watched)
            .await
        {
            Ok(request_id) => {
                self.watch_went(id, node, None, |w| {
                    w.asked = Some((request_id, Instant::now()));
                });
            }
            Err(error) => {
                tracing::debug!(radio = id, node, ?error, "its telemetry not asked for");
                self.watch_went(id, node, None, |w| {
                    w.again_in(WatchState::Unanswered, AGAIN)
                });
            }
        }
    }

    /// Changes how following a node goes, if it is still followed, and as
    /// asked by the request said, if one is, and tells it.
    fn watch_went(
        &self,
        id: RadioId,
        node: u32,
        request_id: Option<u32>,
        change: impl FnOnce(&mut Watching),
    ) -> bool {
        let told = {
            let mut map = self.watches.lock();
            let Some(watching) = map.get_mut(&(id, node)) else {
                return false;
            };
            if request_id.is_some() && watching.asked.map(|(asked, _)| asked) != request_id {
                return false;
            }
            let before = (watching.state, watching.until, watching.scope.clone());
            change(watching);
            ((watching.state, watching.until, watching.scope.clone()) != before)
                .then(|| watching.told(node))
        };
        if let Some(told) = told {
            self.tell(Change::TelemetryWatch(id, node, Some(told)));
        }
        true
    }

    /// What is due: those of a radio not connected wait; those of one
    /// connected are asked when their time comes, and given up on when
    /// their answer takes too long. Those of a radio gone are forgotten.
    fn watches_due(&self) -> Vec<(RadioId, u32, Watched)> {
        let now = Instant::now();
        let mut due = Vec::new();
        let mut told = Vec::new();
        {
            let mut map = self.watches.lock();
            map.retain(|(id, _), _| self.mesh(*id).is_some());
            for (&(id, node), watching) in map.iter_mut() {
                let before = (watching.state, watching.until);
                if self.link(id) != LinkState::Ready {
                    watching.state = WatchState::Waiting;
                    watching.until = None;
                    watching.scope = None;
                    watching.asked = None;
                    watching.next = None;
                } else if let Some((_, at)) = watching.asked {
                    if now.duration_since(at) > ANSWER_WAIT {
                        watching.again_in(WatchState::Unanswered, AGAIN);
                    }
                } else if watching.state == WatchState::Waiting && watching.next.is_none()
                    || watching.next.is_some_and(|next| next <= now)
                {
                    watching.state = WatchState::Asking;
                    watching.next = None;
                    // Taken as asked until the request goes, so that it is
                    // not asked twice meanwhile.
                    watching.asked = Some((0, now));
                    due.push((id, node, watching.watched));
                }
                if (watching.state, watching.until) != before {
                    told.push((id, node, watching.told(node)));
                }
            }
        }
        for (id, node, watch) in told {
            self.tell(Change::TelemetryWatch(id, node, Some(watch)));
        }
        due
    }

    /// What a radio's nodes answered, or sent, that concerns those
    /// followed.
    async fn watch_event(&self, id: RadioId, event: mesh::Event) {
        match event {
            mesh::Event::Reply(mesh::Reply {
                request_id,
                from,
                answer: Answer::Subscribed { seconds, scope },
            }) => {
                self.watch_went(id, from, Some(request_id), |w| {
                    w.asked = None;
                    if seconds == 0 {
                        w.again_in(WatchState::NoRegion, AGAIN_NO_REGION);
                    } else {
                        w.state = WatchState::Following;
                        w.until = Some(crate::store::now() + i64::from(seconds));
                        w.scope = (!scope.is_empty()).then_some(scope);
                        let ahead = u64::from(seconds).saturating_sub(AHEAD).max(60);
                        w.next = Some(Instant::now() + Duration::from_secs(ahead));
                    }
                });
            }
            mesh::Event::Unanswered { request_id, from } => {
                let ours = self.watch_went(id, from, Some(request_id), |w| {
                    w.again_in(WatchState::Unanswered, AGAIN);
                });
                // Its login may be gone, as when it started again: made
                // again next time.
                if ours {
                    self.logins
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&(id, from));
                }
            }
            mesh::Event::Pushed { from, readings, .. } => {
                let reply = crate::radios::telemetry_reply(&readings);
                match self
                    .store
                    .add_pushed(id, from, &reply, crate::store::now())
                    .await
                {
                    Ok(request) => self.tell(Change::Request(id, request)),
                    Err(err) => {
                        tracing::warn!(radio = id, error = format_args!("{err:#}"), "cannot store")
                    }
                }
            }
            _ => {}
        }
    }
}

/// Follows the nodes followed, until meshctl stops.
pub(crate) fn spawn(radios: Radios) {
    let ticking = radios.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(TICK);
        loop {
            tokio::select! {
                _ = every.tick() => {}
                () = ticking.stopped() => return,
            }
            for (id, node, watched) in ticking.watches_due() {
                let radios = ticking.clone();
                tokio::spawn(async move { radios.follow(id, node, watched).await });
            }
        }
    });
    // Each MeshCore radio's own telemetry, read now and then for its charts.
    let reading = radios.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(OWN_TELEMETRY_EVERY);
        loop {
            tokio::select! {
                _ = every.tick() => {}
                () = reading.stopped() => return,
            }
            for (id, mesh) in reading.meshcore_ready() {
                let radios = reading.clone();
                tokio::spawn(async move { radios.keep_own_telemetry(id, mesh).await });
            }
        }
    });
    tokio::spawn(async move {
        let mut changes = radios.subscribe();
        loop {
            let change = tokio::select! {
                change = changes.recv() => change,
                () = radios.stopped() => return,
            };
            match change {
                Ok(Change::Mesh(id, event)) => radios.watch_event(id, event).await,
                Err(RecvError::Closed) => return,
                _ => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asked_again_after_a_while() {
        let mut watching = Watching::new(Watched {
            voltage: Some(0.1),
            temperature: None,
        });
        watching.state = WatchState::Following;
        watching.until = Some(1);
        watching.asked = Some((7, Instant::now()));
        watching.again_in(WatchState::NoRegion, AGAIN_NO_REGION);
        assert_eq!(watching.state, WatchState::NoRegion);
        assert_eq!(watching.until, None);
        assert!(watching.asked.is_none());
        assert!(watching.next.is_some_and(|n| n > Instant::now()));
        let told = watching.told(5);
        assert_eq!(
            (told.node, told.voltage, told.temperature),
            (5, Some(0.1), None)
        );
    }
}
