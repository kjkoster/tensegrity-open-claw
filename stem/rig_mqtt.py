"""The rig's MQTT conventions: one connection, one health topic, one will.

Lives with Stem because Stem owns the broker, and is imported by every Python daemon on the
rig rather than reimplemented in each — a liveness convention that two processes implement
slightly differently is worse than none, because the disagreement only shows up in the
telemetry you went looking at during a failure.

## health/<service>

Every client publishes its own liveness, retained, as one of three words:

    connected     attached now
    disconnected  left deliberately — a stop, a restart, a deploy
    gone          the broker stopped hearing from it

The three are distinguishable only because the first two are published by the client and the
third is published by the *broker*, from the will it was handed at connect time. That is the
whole trick: a process cannot announce its own crash, so it hands the announcement over in
advance and the broker makes it when the connection dies without a goodbye. `disconnected`
and `gone` are therefore a real distinction and not a cosmetic one — the first is somebody
running `systemctl stop`, the second is a segfault, an OOM kill, or a Pi that lost power.

Retained on all three, deliberately. The question a health topic answers is asked by whoever
subscribes *after* the interesting moment, and an unretained tree is empty exactly then.

No leading slash: `health/stem`, not `/health/stem`. A leading slash is legal MQTT but
creates an anonymous empty first level, and `health/#` then matches nothing.

## sys/<owner> and dmx/<owner>

Facts the whole rig is read by go under a rig-wide root with the owner beneath it, retained:
what a process runs on — board, cores, memory — under `sys/`, and where it sits on the
universe under `dmx/`. `sys/#` and `dmx/#` then read the whole rig in one subscription each,
the way `health/#` reads its liveness.

## Everything else

Telemetry publishes under the service's own name — `stem/temperature_c`, `brain/show` — so the
tree says which process asserted a thing, and a dead process's topics stop moving instead of
being quietly taken over.

One field per topic, never a JSON document. A payload that has to be parsed before it can be
read is a payload no browser, `mosquitto_sub` or dashboard can chart, and the structure it
carries is structure MQTT already has: `stem/temperature_c` is the whole path and the
whole value. Nested values expand into nested topics, so a dict becomes a subtree and nothing
downstream has to know it was ever a dict.
"""

import os
import signal
import sys

# The deploy installs paho into every daemon's venv, so a missing one is a broken deploy, and
# the import fails the daemon's start rather than leaving it running unreported.
import paho.mqtt.client as mqtt

HOST = os.environ.get("RIG_MQTT_HOST", "127.0.0.1")
PORT = int(os.environ.get("RIG_MQTT_PORT", "1883"))
# The same value as `stem::KEEPALIVE_S` on the Rust clients.
KEEPALIVE_S = 10
# The longest wait between reconnect attempts, matching the brain's. paho's own default is two
# minutes, which is two minutes of a broker being back and Stem still reading as gone.
RETRY_MAX_S = 30

CONNECTED = "connected"
DISCONNECTED = "disconnected"
GONE = "gone"


def health_topic(service):
    return f"health/{service}"


def sys_topic(service):
    """Where what `service` runs on is published: `sys/stem/board`."""
    return f"sys/{service}"


def flatten(topic, value):
    """Expands one value into `(topic, payload)` pairs, one per scalar field.

    Dicts and lists become subtrees, so structure lives in the topic path where a subscriber
    can filter on it, rather than inside a payload it would have to parse first.

    A `None` publishes an empty payload, which is MQTT's way of *deleting* a retained topic
    rather than storing the word "None" in it. A reading that has gone away — a modem off the
    bus, a station that left, an SSD unmounted — should leave no value behind, because a stale
    one is worse than an absent one.
    """
    if isinstance(value, dict):
        for key, inner in value.items():
            yield from flatten(f"{topic}/{key}", inner)
    elif isinstance(value, (list, tuple)):
        for index, inner in enumerate(value):
            yield from flatten(f"{topic}/{index}", inner)
    elif value is None:
        yield topic, ""
    elif isinstance(value, bool):
        # Before the general case, or `str(True)` capitalises it into something no consumer
        # parses back to a boolean.
        yield topic, "true" if value else "false"
    else:
        yield topic, str(value)


class Telemetry:
    """A client, its service name, and the health contract above.

    Always usable, even with no broker: publishing then does nothing until it connects, and the
    retained topics are replayed then.
    Telemetry is observability, and a daemon that refuses to run because nobody is listening
    has turned its reporting into a dependency of the thing it reports on.
    """

    def __init__(self, service, client):
        self.service = service
        self.client = client
        self.closed = False
        # Every retained topic this service has published, replayed on each connect.
        #
        # Retained state is a promise that a late subscriber sees the live picture, and there
        # are three ways to break it with one client: publish before the CONNACK lands and a
        # QoS 0 message is dropped rather than queued; restart the broker and its retained set
        # goes with it; reconnect after a network blip and nothing re-asserts. Replaying from
        # the connect callback answers all three, and it is the same mechanism `connected`
        # already needed.
        self.retained = {}
        # Every subscription this service holds, renewed on each connect for the same reason the
        # retained topics are replayed: a broker that restarts forgets them, and a client that
        # only subscribed once would stay connected and hear nothing.
        self.subscriptions = []

    @classmethod
    def connect(cls, service, host=HOST, port=PORT):
        # requirements.txt pins paho 2.x, so the current callback API and nothing else.
        client = mqtt.Client(mqtt.CallbackAPIVersion.VERSION2, client_id=service)

        telemetry = cls(service, client)
        # Before connect, not after: the will has to reach the broker in the CONNECT packet,
        # and a will set afterwards protects only the next connection.
        client.will_set(health_topic(service), GONE, retain=True)
        client.on_connect = telemetry.on_connect
        client.on_disconnect = telemetry.on_disconnect
        client.reconnect_delay_set(min_delay=1, max_delay=RETRY_MAX_S)

        # Asynchronous, so a broker that is not up yet is a wait rather than a verdict. The
        # synchronous form raises on a refused connection, and a daemon that gave up there
        # would stay silent for its whole run over a few seconds of startup ordering — which
        # is exactly the failure telemetry is supposed to report on.
        client.connect_async(host, port, keepalive=KEEPALIVE_S)
        client.loop_start()
        print(f"{service}: telemetry to {host}:{port}", file=sys.stderr, flush=True)

        # systemd stops daemons with SIGTERM, whose default disposition ends the process
        # without a word — so every ordinary restart would read as `gone`. Catching it is what
        # makes `disconnected` mean anything at all.
        telemetry.arm_shutdown()
        return telemetry

    def on_connect(self, client, _userdata, _flags, reason, _properties):
        # paho calls this for a refusal too. Announcing `connected` on a connection the broker
        # turned down would be a lie the broker itself then never corrects.
        if reason.is_failure:
            print(f"{self.service}: broker refused the connection: {reason}",
                  file=sys.stderr, flush=True)
            return
        print(f"{self.service}: connected", file=sys.stderr, flush=True)
        self.check(f"publishing {health_topic(self.service)}",
                   client.publish(health_topic(self.service), CONNECTED, retain=True).rc)
        # A copy, because this runs on paho's network thread while the daemon's own thread can
        # add a retained topic at any moment: iterating the live dict then dies with "dictionary
        # changed size", and the exception ends paho's loop and every reconnect after it. A
        # topic added after the copy is published by the thread that added it.
        for topic, payload in list(self.retained.items()):
            self.check(f"publishing {topic}", client.publish(topic, payload, retain=True).rc)
        for topic in self.subscriptions:
            self.check(f"subscribing to {topic}", client.subscribe(topic)[0])

    def check(self, what, rc):
        """Logs a paho call that failed. Not being connected is no failure: publishing then does
        nothing, and the connect callback replays the retained topics and the subscriptions."""
        if rc not in (mqtt.MQTT_ERR_SUCCESS, mqtt.MQTT_ERR_NO_CONN):
            print(f"{self.service}: {what} failed: {mqtt.error_string(rc)}",
                  file=sys.stderr, flush=True)

    def on_disconnect(self, _client, _userdata, _flags, reason, _properties):
        # Success is our own goodbye, which `close` already speaks for.
        if reason.is_failure:
            print(f"{self.service}: lost the broker: {reason}, reconnecting",
                  file=sys.stderr, flush=True)

    def arm_shutdown(self):
        # Signals only, and deliberately no `atexit`. An uncaught exception also ends the
        # interpreter through atexit, and saying `disconnected` there would report a crash as
        # a deliberate stop — the one confusion this contract exists to prevent. A crash must
        # leave the connection to die unannounced, so the broker's `gone` is what is heard.
        for received in (signal.SIGTERM, signal.SIGINT):
            signal.signal(received, self.on_signal)

    def on_signal(self, *_):
        self.close()
        # `os._exit`, not `sys.exit`. Raising SystemExit here starts an orderly interpreter
        # shutdown while daemon threads are parked inside C calls — a blocking frame decode, an
        # HTTP handler, a socket read — and tearing those down mid-call aborts the process with
        # `FATAL: exception not rethrown`, which systemd then records as a failed unit for what
        # was an ordinary `systemctl stop`.
        #
        # Nothing is lost by leaving abruptly: the goodbye above has already been published and
        # waited for, and every log line is written unbuffered.
        os._exit(0)

    def subscribe(self, topic, handler):
        """Hands every message matching `topic` to `handler`, from now and after every reconnect.

        The handler runs on paho's network thread, with paho's message: `.topic`, `.payload`
        as bytes, and `.retain`, which is set only on a replay of a retained topic and never on
        a live publish.
        """
        self.subscriptions.append(topic)
        self.client.message_callback_add(topic, lambda _client, _userdata, message: handler(message))
        # Already connected, the connect callback has been and gone and will not subscribe
        # until the next reconnect. Not yet connected, this is refused, and that callback does it.
        if self.client.is_connected():
            self.check(f"subscribing to {topic}", self.client.subscribe(topic)[0])

    def publish(self, topic, value, retain=False):
        """Publishes under the service's own prefix, one topic per scalar field."""
        self._publish(f"{self.service}/{topic}", value, retain)

    def publish_sys(self, value):
        """Publishes what this process runs on, retained, under `sys/<service>/`."""
        self._publish(sys_topic(self.service), value, retain=True)

    def _publish(self, prefix, value, retain):
        for full, payload in flatten(prefix, value):
            if retain:
                self.retained[full] = payload
            self.check(f"publishing {full}", self.client.publish(full, payload, retain=retain).rc)

    def close(self):
        """Says goodbye deliberately, so the will is never invoked for an orderly stop."""
        if self.closed:
            return
        self.closed = True
        message = self.client.publish(health_topic(self.service), DISCONNECTED, retain=True)
        # Waited on rather than fired and forgotten: the disconnect below races the publish,
        # and losing that race is exactly the case this whole contract exists to distinguish.
        # A goodbye that could not be sent, a broker that is down at the time of the stop among
        # the causes, leaves the will to speak for it.
        if message.rc == mqtt.MQTT_ERR_SUCCESS:
            message.wait_for_publish(timeout=2)
            if not message.is_published():
                print(f"{self.service}: the goodbye was not sent within 2 s; the will speaks for this stop",
                      file=sys.stderr, flush=True)
        else:
            print(f"{self.service}: the goodbye could not be sent: {mqtt.error_string(message.rc)};"
                  " the will speaks for this stop", file=sys.stderr, flush=True)
        self.check("disconnecting", self.client.disconnect())
        rc = self.client.loop_stop()
        if rc != mqtt.MQTT_ERR_SUCCESS:
            print(f"{self.service}: stopping paho's network thread failed: {mqtt.error_string(rc)}",
                  file=sys.stderr, flush=True)
