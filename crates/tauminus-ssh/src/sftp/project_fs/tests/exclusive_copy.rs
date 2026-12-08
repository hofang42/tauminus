// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::sftp::{CHUNK, transfer::publish_new};
use std::time::Duration;
use tauminus_app::ports::SftpError;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

const STAGE: &str = "/project/original";
pub(super) const TARGET: &str = "/project/exclusive-copy-final";

async fn frame(input: &mut (impl AsyncRead + Unpin)) -> std::io::Result<Vec<u8>> {
    let len = input.read_u32().await?;
    assert!((1..=1024 * 1024).contains(&len));
    let mut bytes = vec![0; len as usize + 4];
    bytes[..4].copy_from_slice(&len.to_be_bytes());
    input.read_exact(&mut bytes[4..]).await?;
    Ok(bytes)
}

// Delay each complete reply from the wire peer by the same RTT. Continue
// receiving the next replies while earlier ones are in transit.
async fn delayed(peer: Peer, rtt: Duration) -> (Sftp, Arc<AtomicUsize>) {
    let (client, wire) = tokio::io::duplex(256 * 1024);
    let (link, server) = tokio::io::duplex(256 * 1024);
    tokio::spawn(server::run(server, peer));
    let (mut requests, mut client_out) = tokio::io::split(wire);
    let (mut responses, mut server_in) = tokio::io::split(link);
    let pending = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let (outstanding, highest) = (pending.clone(), peak.clone());
    tokio::spawn(async move {
        while let Ok(packet) = frame(&mut requests).await {
            highest.fetch_max(
                outstanding.fetch_add(1, Ordering::SeqCst) + 1,
                Ordering::SeqCst,
            );
            if server_in.write_all(&packet).await.is_err() {
                break;
            }
        }
    });
    let (tx, mut rx) = mpsc::channel(32);
    tokio::spawn(async move {
        while let Ok(packet) = frame(&mut responses).await {
            if tx.send((Instant::now() + rtt, packet)).await.is_err() {
                break;
            }
        }
    });
    tokio::spawn(async move {
        while let Some((due, packet)) = rx.recv().await {
            tokio::time::sleep_until(due).await;
            pending.fetch_sub(1, Ordering::SeqCst);
            if client_out.write_all(&packet).await.is_err() {
                break;
            }
        }
    });
    (Sftp::from_stream(client, None).await.unwrap(), peak)
}

async fn contents(sftp: &Sftp, path: &str) -> Vec<u8> {
    let reader = sftp.open_read(path).await.unwrap();
    let mut bytes = Vec::new();
    while (bytes.len() as u64) < reader.entry().size {
        let count = (reader.entry().size - bytes.len() as u64).min(u64::from(CHUNK));
        bytes.extend(
            reader
                .read(bytes.len() as u64, u32::try_from(count).unwrap())
                .await
                .unwrap(),
        );
    }
    reader.close().await;
    bytes
}

struct Sample {
    measured_rtt: Duration,
    reads: usize,
    writes: usize,
    copies: usize,
    peak: usize,
    elapsed: Duration,
}

async fn sample(
    support: Option<bool>,
    size: usize,
    read_limit: usize,
    rtt: Duration,
    fault: Option<PeerFailure>,
) -> Sample {
    let mut peer = Peer::new(false, false);
    peer.extensions.copy_data = support;
    peer.read_limit = read_limit;
    let (stop, cancelled) = watch::channel(());
    let cancel = fault == Some(PeerFailure::CancelPublicWrite);
    let partial = fault == Some(PeerFailure::CopyPartial);
    peer.failure = fault;
    if cancel {
        peer.cancel_public_write = Some(stop.clone());
    }
    let bytes: Vec<_> = (0..size)
        .map(|i| (i ^ (i >> 9) ^ (i >> 17)).to_le_bytes()[0])
        .collect();
    peer.original().data.clone_from(&bytes);
    let reads = peer.reads.clone();
    let writes = peer.writes.clone();
    let copies = peer.copy_calls.clone();
    let (session, peak) = delayed(peer, rtt).await;
    assert_eq!(
        (
            session.copy_data,
            session.hardlink,
            session.read_len,
            session.write_len
        ),
        (support.is_some(), false, CHUNK, CHUNK)
    );
    let scratch = std::env::temp_dir().join(format!(
        "tauminus-publication-{:016x}",
        rand::random::<u64>()
    ));
    std::fs::create_dir(&scratch).unwrap();
    let receipt = scratch.join("receipt");
    std::fs::write(&receipt, []).unwrap();
    let probe = Instant::now();
    session.raw.lstat(STAGE).await.unwrap();
    let measured_rtt = probe.elapsed();
    let start = Instant::now();
    let result = publish_new(&session, STAGE, TARGET, &receipt, Some(&cancelled), None).await;
    let elapsed = start.elapsed();
    let counts = Sample {
        measured_rtt,
        reads: reads.load(Ordering::Relaxed),
        writes: writes.load(Ordering::Relaxed),
        copies: copies.load(Ordering::Relaxed),
        peak: peak.load(Ordering::SeqCst),
        elapsed,
    };
    assert!(!receipt.exists());
    std::fs::remove_dir(scratch).unwrap();
    if cancel || partial {
        assert!(
            matches!(result, Err(SftpError::PublicationIncomplete(ref note))
            if note.contains(STAGE) && note.contains(TARGET)),
            "{result:?}"
        );
        assert_eq!(contents(&session, STAGE).await, bytes);
        let visible = contents(&session, TARGET).await;
        assert!(!visible.is_empty());
        assert_eq!(visible, bytes[..visible.len()]);
    } else {
        result.unwrap();
        assert_eq!(contents(&session, TARGET).await, bytes);
        assert!(session.raw.lstat(STAGE).await.is_err());
    }
    counts
}

#[tokio::test]
async fn exclusive_copy_uses_negotiated_handles_or_bounded_short_reads() {
    for support in [None, Some(false), Some(true)] {
        let run = sample(
            support,
            8 * CHUNK as usize + 17,
            CHUNK as usize / 2 - 31,
            Duration::from_millis(2),
            None,
        )
        .await;
        assert_eq!(run.copies, usize::from(support.is_some()));
        if support == Some(true) {
            assert_eq!((run.reads, run.writes), (0, 0));
        } else {
            assert!(run.reads > 9);
            assert_eq!(run.reads, run.writes);
            assert_eq!(run.peak, 2);
        }
    }
}

#[tokio::test]
async fn cancelling_after_the_server_writes_preserves_the_completed_stage() {
    for support in [None, Some(true)] {
        sample(
            support,
            6 * CHUNK as usize,
            CHUNK as usize,
            Duration::ZERO,
            Some(PeerFailure::CancelPublicWrite),
        )
        .await;
    }
}

#[tokio::test]
async fn exclusive_copy_preserves_partial_failures_and_resumes_after_a_clean_decline() {
    let block = CHUNK as usize;
    let partial = sample(
        Some(true),
        block,
        block,
        Duration::ZERO,
        Some(PeerFailure::CopyPartial),
    )
    .await;
    assert_eq!((partial.copies, partial.writes), (1, 0));
    let after_range = sample(
        Some(true),
        8 * 1024 * 1024 + 53,
        block,
        Duration::ZERO,
        Some(PeerFailure::CopySecondDenied),
    )
    .await;
    assert_eq!(
        (after_range.copies, after_range.reads, after_range.writes),
        (2, 1, 1)
    );
    let empty = sample(Some(true), 0, block, Duration::ZERO, None).await;
    assert_eq!((empty.copies, empty.reads, empty.writes), (0, 0, 0));
}

#[tokio::test]
#[ignore = "wall-clock SFTP publication measurement"]
#[expect(
    clippy::print_stdout,
    reason = "the explicitly requested benchmark prints each sample"
)]
async fn measure_exclusive_copy() {
    let size = 2 * 1024 * 1024;
    for support in [None, Some(false), Some(true)] {
        for _ in 0..3 {
            let run = sample(
                support,
                size,
                CHUNK as usize,
                Duration::from_millis(50),
                None,
            )
            .await;
            println!(
                "bytes={size} block={CHUNK} reply_delay_ms=50 copy_data={support:?} probe_rtt_us={} reads={} writes={} copies={} peak={} elapsed_ms={}",
                run.measured_rtt.as_micros(),
                run.reads,
                run.writes,
                run.copies,
                run.peak,
                run.elapsed.as_millis()
            );
        }
    }
}
