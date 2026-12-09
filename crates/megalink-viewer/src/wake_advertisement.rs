use async_io::Timer;
use futures_lite::{StreamExt, future};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use zbus::fdo::ObjectManagerProxy;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{MatchRule, MessageStream, Proxy, message::Type, proxy::CacheProperties};

const BLUEZ: &str = "org.bluez";
const DEVICE: &str = "org.bluez.Device1";
const WAKE: &str = "c26fe3f8-3254-4afb-9bba-7c5d854f76a0";
const SCAN_TIME: Duration = Duration::from_secs(5);

pub fn observe(mac: &str) -> Option<Instant> {
    future::block_on(async {
        future::race(async { scan(mac).await.ok().flatten() }, async {
            Timer::after(Duration::from_secs(8)).await;
            None
        })
        .await
    })
}

async fn scan(mac: &str) -> zbus::Result<Option<Instant>> {
    let connection = zbus::connection::Builder::system()?
        .method_timeout(Duration::from_secs(1))
        .build()
        .await?;
    let manager = ObjectManagerProxy::builder(&connection)
        .destination(BLUEZ)?
        .path("/")?
        .build()
        .await?;
    let objects = manager.get_managed_objects().await?;
    let mut matches = objects.iter().filter_map(|(path, interfaces)| {
        let device = interfaces.get(DEVICE)?;
        let address = <&str>::try_from(device.get("Address")?).ok()?;
        let bonded = bool::try_from(device.get("Bonded")?).ok()?;
        let adapter = OwnedObjectPath::try_from(device.get("Adapter")?.try_clone().ok()?).ok()?;
        (bonded && address.eq_ignore_ascii_case(mac)).then_some((path, adapter))
    });
    let Some((device, adapter_path)) = matches.next() else {
        return Ok(None);
    };
    if matches.next().is_some() {
        return Ok(None);
    }
    let adapter = zbus::proxy::Builder::<Proxy<'_>>::new(&connection)
        .destination(BLUEZ)?
        .path(adapter_path)?
        .interface("org.bluez.Adapter1")?
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    if !adapter.get_property::<bool>("Powered").await?
        || adapter.get_property::<bool>("Discovering").await?
    {
        return Ok(None);
    }
    let filter: HashMap<&str, Value<'_>> = [
        ("UUIDs", Value::from(vec![WAKE])),
        ("Transport", Value::from("le")),
    ]
    .into();
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(BLUEZ)?
        .interface("org.freedesktop.DBus.Properties")?
        .member("PropertiesChanged")?
        .path(device.as_str())?
        .arg(0, DEVICE)?
        .build();
    adapter
        .call::<_, _, ()>("SetDiscoveryFilter", &(filter,))
        .await?;
    adapter.call::<_, _, ()>("StartDiscovery", &()).await?;
    let mut messages = MessageStream::for_match_rule(rule, &connection, Some(8)).await?;
    let observed = future::race(
        async {
            while let Some(Ok(message)) = messages.next().await {
                let Ok((_, changes, _)) =
                    message
                        .body()
                        .deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
                else {
                    continue;
                };
                // BlueZ emits fresh RSSI for UUID-filtered reports even if Device1.UUIDs is cached.
                if matches!(
                    changes
                        .get("RSSI")
                        .and_then(|value| i16::try_from(value).ok()),
                    Some(-127..=20)
                ) {
                    return Some(Instant::now());
                }
            }
            None
        },
        async {
            Timer::after(SCAN_TIME).await;
            None
        },
    )
    .await;
    adapter.call::<_, _, ()>("StopDiscovery", &()).await?;
    if adapter.get_property::<bool>("Discovering").await? {
        return Ok(None);
    }
    Ok(observed)
}
