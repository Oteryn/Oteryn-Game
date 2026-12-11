// APP-3 wrappers over the single existing fresh-admission fixture implementation.
impl Source {
    pub(crate) fn appearance_observer(
        now: i64,
        account: String,
        character: CharacterId,
    ) -> TestResult<Self> {
        let mut current = Self::new(now)?.current;
        current.account_id = account;
        current.character_id = character;
        Self::with_current(now, current)
    }
    pub(crate) fn appearance_observer_request(
        &self,
        character: &str,
        now: i64,
    ) -> TestResult<FreshAdmissionCommitRequestV1> {
        self.request_for(
            checked(GameSessionId::decode(&super::super::fixture::id(110)))?,
            checked(AuthenticatedTransportRefV1::decode(&[8; 16]))?,
            Some((&self.current.account_id, character)),
            now,
        )
    }

    /// Sign a successor against the loaded runtime publication. The native
    /// player-trade fixture publishes a different world-policy revision.
    pub(crate) fn published_runtime_request(
        &self,
        session: GameSessionId,
        transport: AuthenticatedTransportRefV1,
        nonce: [u8; 32],
    ) -> TestResult<FreshAdmissionCommitRequestV1> {
        let now = self.now;
        let current = &self.current;
        let header = r#"{"alg":"Ed25519","kid":"fresh-1","typ":"oteryn-admission+jwt"}"#;
        let mut payload: serde_json::Value = serde_json::from_str(&fresh_payload())?;
        let uuid = crate::gameplay_transport::canonical_uuid;
        payload["iat"] = now.into();
        payload["nbf"] = now.into();
        payload["exp"] = (now + 10).into();
        payload["jti"] = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(nonce)
            .into();
        payload["attempt_ref"] = "00000000-0000-7000-8000-000000000002".into();
        payload["account_id"] = current.account_id.clone().into();
        payload["character_id"] = uuid(current.character_id.as_bytes()).into();
        payload["world_id"] = uuid(current.world_id.as_bytes()).into();
        payload["channel_id"] = uuid(current.channel_id.as_bytes()).into();
        payload["account_security_generation"] = self.security_generation.to_string().into();
        payload["scope_ownership_generation"] =
            current.scope_ownership_generation.to_string().into();
        for (key, revision) in [
            ("route_revision", &current.route_revision),
            (
                "runtime_observation_revision",
                &current.runtime_observation_revision,
            ),
            ("ruleset_revision", &current.ruleset_revision),
            ("content_revision", &current.content_revision),
            ("map_revision", &current.map_revision),
            ("world_policy_revision", &current.world_policy_revision),
            ("offer_revision", &current.offer_revision),
        ] {
            payload[key] = revision.as_str().into();
        }
        let token = signed_token(&self.key, header, payload.to_string());
        let facts = checked(verify_fresh_grant_durability_v1(
            &token,
            now,
            &FreshDurabilityTrustContext::from_owning_source(self),
            &FreshDurabilityCurrentAuthorityV1::from_owning_source(self),
        ))?;
        let authorization = checked(FreshAdmissionCommitAuthorizationV1::new(
            &facts, session, transport, self, now,
        ))?;
        let transition = checked(FreshAdmissionClaimTransitionV1::prepare(
            self,
            &authorization,
            now,
        ))?;
        let mut flow = checked(FreshAdmissionDurabilityFlowV1::begin(
            authorization,
            transition,
        ))?;
        let mut capture = Capture(None);
        checked(flow.submit(&mut capture))?;
        capture
            .0
            .ok_or_else(|| "fresh fixture did not submit".into())
    }
}

impl Source {
    // Use the owning publisher's exact current signing revision, including its source time.
    // The observer refreshes this publication; it never reconstructs authority from a receipt.
    fn published_signing_trust(
        &self,
    ) -> Result<FreshSigningTrustObservationV1, Fnd04EvidenceError> {
        let row = self
            .rows
            .iter()
            .find(|row| matches!(&row.key, AdmissionAuthorityGuardKeyV1::SigningTrust { key_id, profile } if key_id == "fresh-1" && profile == PRE_ADMISSION_PROFILE))
            .ok_or(Fnd04EvidenceError::ExplicitlyDenied)?;
        let mut proof = provenance(
            FreshEvidencePurposeV1::SigningTrust,
            row.source.source_observed_at,
        );
        proof.source_authority = row.source.authority.clone();
        proof.source_revision = row.source.source_revision;
        proof.accepted_source_revision = row.source.source_revision;
        proof.decision_identity = row.source.decision_identity.clone();
        proof.accepted_decision_identity = row.source.decision_identity.clone();
        proof.publication_revision = row.publication_revision;
        proof.clock_uncertainty_seconds = row.source.clock_uncertainty_seconds;
        Ok(FreshSigningTrustObservationV1 {
            key_id: "fresh-1".into(),
            public_key: self.key.verifying_key().to_bytes(),
            trusted: true,
            provenance: proof,
        })
    }
}
