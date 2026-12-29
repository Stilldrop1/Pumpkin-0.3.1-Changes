use crate::{
    ServerPacket, VarInt,
    ser::{NetworkReadExt, ReadingError},
};
use pumpkin_data::packet::serverbound::play::DEBUG_SUBSCRIPTION_REQUEST;
use pumpkin_macros::java_packet;
use pumpkin_util::version::JavaMinecraftVersion;

#[java_packet(DEBUG_SUBSCRIPTION_REQUEST)]
pub struct SDebugSubscriptionRequest {
    pub sample_type: VarInt,
}

impl SDebugSubscriptionRequest {
    pub const TICK_TIME: i32 = 0;
}

impl<'a> ServerPacket<'a> for SDebugSubscriptionRequest {
    fn read(bytebuf: &mut &'a [u8], _version: &JavaMinecraftVersion) -> Result<Self, ReadingError> {
        Ok(Self {
            sample_type: bytebuf.get_var_int()?,
        })
    }
}

impl crate::ClientPacket for SDebugSubscriptionRequest {
    fn write_packet_data(
        &self,
        mut write: impl std::io::Write,
        _version: &JavaMinecraftVersion,
    ) -> Result<(), crate::ser::WritingError> {
        use crate::ser::NetworkWriteExt;
        write.write_var_int(&self.sample_type)?;
        Ok(())
    }
}

/// Everything that the client wants from now on. The packet above only knows the first number,
/// and plugins see it like that.
pub struct SDebugSubscriptions(pub Vec<VarInt>);

impl crate::packet::MultiVersionJavaPacket for SDebugSubscriptions {
    fn to_id(version: JavaMinecraftVersion) -> i32 {
        SDebugSubscriptionRequest::to_id(version)
    }
}

impl SDebugSubscriptions {
    const MAX: i32 = 32;
}

impl<'a> ServerPacket<'a> for SDebugSubscriptions {
    fn read(bytebuf: &mut &'a [u8], _version: &JavaMinecraftVersion) -> Result<Self, ReadingError> {
        let count = bytebuf.get_var_int()?.0;
        if !(0..=Self::MAX).contains(&count) {
            return Err(ReadingError::TooLarge("debug subscriptions".into()));
        }
        let subscriptions = (0..count).map(|_| bytebuf.get_var_int());
        Ok(Self(subscriptions.collect::<Result<_, _>>()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pumpkin_data::packet::CURRENT_MC_VERSION;

    #[test]
    fn a_list_of_subscriptions_is_read() -> Result<(), ReadingError> {
        let read = |mut bytes: &[u8]| SDebugSubscriptions::read(&mut bytes, &CURRENT_MC_VERSION);
        let ids: Vec<_> = read(&[2, 4, 0])?.0.iter().map(|id| id.0).collect();
        assert_eq!(ids, [4, SDebugSubscriptionRequest::TICK_TIME]);
        assert!(read(&[0])?.0.is_empty());
        assert!(read(&[33]).is_err());
        Ok(())
    }
}
