use ccterminal_lib::flow::{Flow, LIMIT};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

const PART: usize = 16 * 1024;

/// 別のスレッドで実行し、終わったときに結果が届く。
fn run<T: Send + 'static>(
    flow: &Arc<Flow>,
    work: impl FnOnce(&Flow) -> T + Send + 'static,
) -> Receiver<T> {
    let (sender, receiver) = mpsc::channel();
    let flow = flow.clone();
    thread::spawn(move || sender.send(work(&flow)));
    receiver
}

fn assert_blocked<T: PartialEq + std::fmt::Debug>(result: &Receiver<T>) {
    let wait = result.recv_timeout(Duration::from_millis(200));
    assert_eq!(wait, Err(RecvTimeoutError::Timeout));
}

fn finished<T>(result: &Receiver<T>) -> T {
    result.recv_timeout(Duration::from_secs(5)).unwrap()
}

#[test]
fn pauses_at_64kb() {
    let flow = Arc::new(Flow::new());
    // 上限の1バイト手前までは止まらない
    finished(&run(&flow, |flow| {
        for _ in 0..3 {
            flow.push(&[b'a'; PART]);
        }
        flow.push(&[b'a'; PART - 1]);
    }));
    let push = run(&flow, |flow| flow.push(b"b"));
    assert_blocked(&push);

    // 送っただけでは再開しない。表示が終わると再開する
    assert_eq!(flow.next().unwrap().len(), LIMIT);
    assert_blocked(&push);
    flow.ack();
    finished(&push);
}

#[test]
fn waits_for_ack() {
    let flow = Arc::new(Flow::new());
    let first = run(&flow, Flow::next);
    assert_blocked(&first);
    flow.push(b"1");
    assert_eq!(finished(&first).unwrap(), b"1");

    // 前の分の表示が終わるまで送らず、その間の分は1回にまとめる
    let second = run(&flow, Flow::next);
    flow.push(b"2");
    flow.push(b"3");
    assert_blocked(&second);
    flow.ack();
    assert_eq!(finished(&second).unwrap(), b"23");
}

#[test]
fn no_bytes_lost() {
    let data: Vec<u8> = (0..3_000_000u32).map(|n| (n * 7 / 3) as u8).collect();
    let flow = Arc::new(Flow::new());
    let input = data.clone();
    let reading = run(&flow, move |flow| {
        let mut rest = &input[..];
        // 読み取りの長さを、1バイトから16KBまで変える
        for step in 0.. {
            if rest.is_empty() {
                break;
            }
            let length = (step * 997 % PART + 1).min(rest.len());
            flow.push(&rest[..length]);
            rest = &rest[length..];
        }
        flow.finish();
    });
    let sending = run(&flow, |flow| {
        let mut all = Vec::new();
        let mut largest = 0;
        while let Some(bytes) = flow.next() {
            largest = largest.max(bytes.len());
            all.extend(bytes);
            flow.ack();
        }
        (all, largest)
    });
    finished(&reading);
    let (all, largest) = finished(&sending);
    assert!(all == data, "{} / {}", all.len(), data.len());
    assert!(largest < LIMIT + PART, "{largest}");
}

#[test]
fn finish_sends_the_rest() {
    let flow = Arc::new(Flow::new());
    flow.push(b"1");
    assert_eq!(flow.next().unwrap(), b"1");
    flow.push(b"2");
    flow.finish();
    let rest = run(&flow, Flow::next);
    assert_blocked(&rest);
    flow.ack();
    assert_eq!(finished(&rest).unwrap(), b"2");
    // 最後の分の表示は待たない
    assert_eq!(finished(&run(&flow, Flow::next)), None);
}

#[test]
fn discard_releases_both_sides() {
    let flow = Arc::new(Flow::new());
    let push = run(&flow, |flow| flow.push(&[0; LIMIT]));
    assert_blocked(&push);
    flow.discard();
    finished(&push);
    assert_eq!(finished(&run(&flow, Flow::next)), None);
    finished(&run(&flow, |flow| flow.push(&[0; LIMIT])));

    let flow = Arc::new(Flow::new());
    let next = run(&flow, Flow::next);
    assert_blocked(&next);
    flow.discard();
    assert_eq!(finished(&next), None);
}
