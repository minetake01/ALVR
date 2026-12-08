use super::{
    MultiplexedSocketReader, MultiplexedSocketWriter, ReconstructedPacket,
    SHARD_COMMON_PREFIX_SIZE, ShardPrefix, SocketConnectionConfig, StreamRecvQueues,
};
use crate::LOCAL_IP;
use alvr_common::{ConResult, HandleTryAgain, anyhow::Result};
use socket2::{MaybeUninitSlice, SockRef, Socket};
use std::ffi::c_int;
use std::{
    cmp::Ordering,
    collections::HashMap,
    mem::MaybeUninit,
    net::{IpAddr, UdpSocket},
    ptr,
    sync::Arc,
    time::{Duration, Instant},
};

const PROBE_PACKET: &[u8] = b"ALVR_PRB";
const PROBE_ACK_PACKET: &[u8] = b"ALVR_ACK";
const PROBE_SEND_INTERVAL: Duration = Duration::from_millis(50);
const PROBE_ANSWER_INTERVAL: Duration = Duration::from_millis(250);

pub const SHARD_PREFIX_SIZE: usize = SHARD_COMMON_PREFIX_SIZE;

fn socket_peek(socket: &Socket, buffer: &mut [u8]) -> ConResult<usize> {
    #[cfg(windows)]
    const FLAGS: c_int = 0x02 | 0x8000; // MSG_PEEK | MSG_PARTIAL
    #[cfg(not(windows))]
    const FLAGS: c_int = 0x02 | 0x20; // MSG_PEEK | MSG_TRUNC

    let buffer =
        MaybeUninitSlice::new(unsafe { &mut *(ptr::from_mut(buffer) as *mut [MaybeUninit<u8>]) });
    // NB: Using the non vectored call doesn't seem to work
    Ok(socket
        .recv_vectored_with_flags(&mut [buffer], FLAGS)
        .handle_try_again()?
        .0)
}

pub fn bind(local_port: u16, peer_ip: IpAddr, peer_port: u16) -> Result<UdpSocket> {
    let socket = UdpSocket::bind((LOCAL_IP, local_port))?;
    socket.connect((peer_ip, peer_port))?;

    Ok(socket)
}

pub fn probe_peer(socket: &UdpSocket, timeout: Duration) -> Result<bool> {
    socket.set_read_timeout(Some(PROBE_SEND_INTERVAL))?;

    let deadline = Instant::now() + timeout;
    let mut next_probe_instant = Instant::now();
    let mut buffer = [0; SHARD_PREFIX_SIZE];
    while Instant::now() < deadline {
        if Instant::now() >= next_probe_instant {
            socket.send(PROBE_PACKET).ok();
            next_probe_instant = Instant::now() + PROBE_SEND_INTERVAL;
        }

        if let Ok(size) = socket.recv(&mut buffer)
            && &buffer[..size] == PROBE_ACK_PACKET
        {
            return Ok(true);
        }
    }

    Ok(false)
}

pub fn answer_probes(socket: &UdpSocket, timeout: Duration) -> Result<()> {
    socket.set_read_timeout(Some(PROBE_SEND_INTERVAL))?;

    let peek_socket = SockRef::from(socket);
    let mut deadline = Instant::now() + timeout;
    let mut buffer = [0; SHARD_PREFIX_SIZE];
    while Instant::now() < deadline {
        let Ok(size) = socket_peek(&peek_socket, &mut buffer) else {
            continue;
        };

        if buffer.get(..size) != Some(PROBE_PACKET) {
            break;
        }

        socket.recv(&mut buffer).ok();
        socket.send(PROBE_ACK_PACKET).ok();

        deadline = deadline.min(Instant::now() + PROBE_ANSWER_INTERVAL);
    }

    Ok(())
}

pub struct MultiplexedUdpWriter {
    inner: Arc<Socket>,
    max_packet_size: usize,
}

impl MultiplexedSocketWriter for MultiplexedUdpWriter {
    fn payload_offset(&self) -> usize {
        SHARD_PREFIX_SIZE
    }

    fn send(&self, stream_id: u16, packet_index: u32, buffer: &mut Vec<u8>) -> Result<()> {
        super::send_sharded(
            buffer,
            SHARD_PREFIX_SIZE,
            self.max_packet_size,
            stream_id,
            packet_index,
            |shard| {
                self.inner.send(shard)?;

                Ok(())
            },
        )
    }
}

const INLINE_BITSET_WORDS: usize = 4; // 256 shards inline (~350 KB frame) with zero heap allocation

enum ShardBitsetStorage {
    Inline([u64; INLINE_BITSET_WORDS]),
    Heap(Vec<u64>),
}

struct ShardBitset {
    storage: ShardBitsetStorage,
    received_count: usize,
}

impl ShardBitset {
    fn new(shards_count: usize) -> Self {
        let words = shards_count.div_ceil(64);
        let storage = if words <= INLINE_BITSET_WORDS {
            ShardBitsetStorage::Inline([0; INLINE_BITSET_WORDS])
        } else {
            ShardBitsetStorage::Heap(vec![0; words])
        };
        Self {
            storage,
            received_count: 0,
        }
    }

    #[inline]
    fn words(&self) -> &[u64] {
        match &self.storage {
            ShardBitsetStorage::Inline(arr) => arr,
            ShardBitsetStorage::Heap(vec) => vec,
        }
    }

    #[inline]
    fn words_mut(&mut self) -> &mut [u64] {
        match &mut self.storage {
            ShardBitsetStorage::Inline(arr) => arr,
            ShardBitsetStorage::Heap(vec) => vec,
        }
    }

    #[inline]
    fn contains(&self, index: usize) -> bool {
        let word = index / 64;
        let bit = index % 64;
        self.words()
            .get(word)
            .is_some_and(|w| (w & (1u64 << bit)) != 0)
    }

    #[inline]
    fn insert(&mut self, index: usize) -> bool {
        let word = index / 64;
        let bit = index % 64;
        let mask = 1u64 << bit;
        let slot = &mut self.words_mut()[word];
        if (*slot & mask) != 0 {
            false
        } else {
            *slot |= mask;
            self.received_count += 1;
            true
        }
    }

    #[inline]
    fn len(&self) -> usize {
        self.received_count
    }
}

// We need to store the size separately because we use the buffer as uninitialized memory and
// the capacity cannot be set precisely.
struct InProgressPacket {
    buffer: Vec<u8>,    // contains the prefix region (0..SHARD_PREFIX_SIZE) + payload
    buffer_size: usize, // size of the packet counting prefix
    shards_count: usize,
    received_shards: ShardBitset,
}

pub struct MultiplexedUdpReader {
    inner: Arc<Socket>,
    max_packet_size: usize,
    recv_buffer: Vec<MaybeUninit<u8>>,
    in_progress_packets: HashMap<u16, HashMap<u32, InProgressPacket>>,
}

impl MultiplexedSocketReader for MultiplexedUdpReader {
    fn payload_offset(&self) -> usize {
        SHARD_PREFIX_SIZE
    }

    fn recv(&mut self, stream_queues: &HashMap<u16, StreamRecvQueues>) -> ConResult {
        let max_shard_data_size = self.max_packet_size - SHARD_PREFIX_SIZE;

        // Single recv() syscall per datagram (avoids MSG_PEEK + recv double syscall).
        let received_size = self
            .inner
            .recv(&mut self.recv_buffer)
            .handle_try_again()?;
        if received_size < SHARD_PREFIX_SIZE || received_size > self.max_packet_size {
            return alvr_common::try_again();
        }

        // SAFETY: `recv` initialized `0..received_size`.
        let received = unsafe {
            std::slice::from_raw_parts(self.recv_buffer.as_ptr().cast::<u8>(), received_size)
        };

        // The values obtained from the prefix (stream ID, packet index, shards count, shard index)
        // could be corrupted somehow. This method has safety checks against corrupted values and
        // the relative packet would be discarded.
        let ShardPrefix {
            stream_id,
            packet_index,
            shards_count: maybe_shards_count,
            shard_index,
        } = ShardPrefix::read(&received[..SHARD_PREFIX_SIZE]);

        if maybe_shards_count == 0 {
            return alvr_common::try_again();
        }

        let Some(queues) = stream_queues.get(&stream_id) else {
            return alvr_common::try_again();
        };
        let in_progress_packets = self.in_progress_packets.entry(stream_id).or_default();

        let in_progress_packet = if let Some(packet) = in_progress_packets.get_mut(&packet_index) {
            packet
        } else if let Some(mut buffer) = queues.used_buffer_receiver.try_recv().ok().or_else(|| {
            // By default, try to dequeue a used buffer. In case none were found, recycle one of the
            // in progress packets, chances are these buffers are "dead" because one of their shards
            // has been dropped by the network.
            let idx = *in_progress_packets.iter().next()?.0;
            Some(in_progress_packets.remove(&idx).unwrap().buffer)
        }) {
            // The first shard prefix will dictate the actual number of shards of the packet. The
            // reserved capacity is an upper bound: we don't know yet the exact size, the last
            // shard could be smaller than max_shard_data_size
            buffer.clear();
            buffer.reserve(SHARD_PREFIX_SIZE + max_shard_data_size * maybe_shards_count);
            // Initialize prefix region so set_len() never exposes uninitialized bytes.
            buffer.resize(SHARD_PREFIX_SIZE, 0);

            in_progress_packets
                .entry(packet_index)
                .or_insert(InProgressPacket {
                    buffer,
                    buffer_size: SHARD_PREFIX_SIZE,
                    shards_count: maybe_shards_count,
                    received_shards: ShardBitset::new(maybe_shards_count),
                })
        } else {
            // This branch may be hit in case the thread related to the stream hangs for some reason
            return alvr_common::try_again();
        };

        if shard_index >= in_progress_packet.shards_count
            || in_progress_packet.received_shards.contains(shard_index)
        {
            return alvr_common::try_again();
        }

        let data = &received[SHARD_PREFIX_SIZE..];
        let dest_offset = shard_index * max_shard_data_size;
        let dest_end_in_spare = dest_offset + data.len();
        let spare = in_progress_packet.buffer.spare_capacity_mut();
        if dest_end_in_spare > spare.len() {
            return alvr_common::try_again();
        }

        // SAFETY: `dest_end_in_spare <= spare.len()` and source/dest do not overlap.
        unsafe {
            ptr::copy_nonoverlapping(
                data.as_ptr(),
                spare.as_mut_ptr().add(dest_offset).cast::<u8>(),
                data.len(),
            );
        }

        in_progress_packet.buffer_size = usize::max(
            in_progress_packet.buffer_size,
            SHARD_PREFIX_SIZE + dest_end_in_spare,
        );
        in_progress_packet.received_shards.insert(shard_index);

        // Check if packet is complete (and not dummy) and send
        if in_progress_packet.received_shards.len() == in_progress_packet.shards_count {
            if let Some(mut packet) = in_progress_packets.remove(&packet_index) {
                // All writing was done to uninit capacity, here we set the final buffer length
                unsafe { packet.buffer.set_len(packet.buffer_size) };

                queues
                    .packet_queue
                    .send(ReconstructedPacket {
                        index: packet_index,
                        buffer: packet.buffer,
                    })
                    .ok();
            }

            // Discard older in-progress packets
            while let Some((idx, _)) = in_progress_packets
                .iter()
                .find(|(idx, _)| super::wrapping_cmp(**idx, packet_index) == Ordering::Less)
            {
                let idx = *idx; // fix borrow rule
                let packet = in_progress_packets.remove(&idx).unwrap();

                // Recycle buffer
                queues.used_buffer_sender.send(packet.buffer).ok();
            }
        }

        Ok(())
    }
}

pub fn split_multiplexed(
    socket: UdpSocket,
    config: &SocketConnectionConfig,
) -> Result<(MultiplexedUdpWriter, MultiplexedUdpReader)> {
    let socket = Arc::new(Socket::from(socket));
    crate::configure_socket(&socket, config)?;

    let writer = MultiplexedUdpWriter {
        inner: Arc::clone(&socket),
        max_packet_size: config.max_packet_size,
    };

    let reader = MultiplexedUdpReader {
        inner: socket,
        max_packet_size: config.max_packet_size,
        recv_buffer: vec![MaybeUninit::uninit(); config.max_packet_size],
        in_progress_packets: HashMap::new(),
    };

    Ok((writer, reader))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shard_bitset_inline_and_duplicates() {
        let mut bs = ShardBitset::new(100);
        assert!(matches!(bs.storage, ShardBitsetStorage::Inline(_)));
        assert!(!bs.contains(0));
        assert!(bs.insert(0));
        assert!(!bs.insert(0));
        assert!(bs.contains(0));
        assert!(bs.insert(99));
        assert_eq!(bs.len(), 2);
    }

    #[test]
    fn shard_bitset_heap_for_large_frames() {
        let mut bs = ShardBitset::new(300);
        assert!(matches!(bs.storage, ShardBitsetStorage::Heap(_)));
        assert!(bs.insert(299));
        assert!(bs.contains(299));
        assert!(!bs.contains(298));
        assert_eq!(bs.len(), 1);
    }
}
