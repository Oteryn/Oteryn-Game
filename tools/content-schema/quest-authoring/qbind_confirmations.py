"""Recognize an unambiguous, effect-free dialogue before the first route stop."""


def opening_chain(trigger, track):
    final = trigger["callback"]
    prompts = trigger.get("alternatives", [])
    if len(prompts) != 2 or final["topic"] != len(prompts) or final["next_topic"] != 0:
        return False
    if len(final["keywords"]) != 1:
        return False
    # A prompt may only change the topic. Match the complete shape so new
    # effect fields cannot silently become part of this test control.
    for topic, prompt in enumerate(prompts):
        expected = {
            "quest": final["quest"], "npc": final["npc"],
            "key": prompt["key"], "keywords": prompt["keywords"] if not topic else final["keywords"],
            "topic": topic, "next_topic": topic + 1,
            "storage": [{"track": track, "minimum": 0, "maximum": 0, "set": 0, "preserve": True}],
            "take": [], "give": None, "outfit": None, "achievement": None,
            "completes": False, "requires_premium": False,
            "reply": prompt["reply"], "sources": prompt["sources"],
        }
        if prompt != expected:
            return False
    return True
