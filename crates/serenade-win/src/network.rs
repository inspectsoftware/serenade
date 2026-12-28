use windows::{
    Win32::{
        Networking::NetworkListManager::{
            INetwork, INetworkCostManager, INetworkListManager, NLM_CONNECTION_COST_FIXED,
            NLM_CONNECTION_COST_OVERDATALIMIT, NLM_CONNECTION_COST_ROAMING,
            NLM_CONNECTION_COST_VARIABLE, NLM_ENUM_NETWORK_CONNECTED, NetworkListManager,
        },
        System::Com::{CLSCTX_ALL, CoCreateInstance},
    },
    core::{Interface, Result},
};

use crate::use_com_on_this_thread;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CurrentNetwork {
    pub id: Option<String>,
    pub is_metered: bool,
}

pub fn current_network() -> Result<CurrentNetwork> {
    use_com_on_this_thread()?;
    let list: INetworkListManager =
        unsafe { CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)? };
    Ok(CurrentNetwork {
        id: connected_network(&list)?,
        is_metered: is_metered(&list)?,
    })
}

fn connected_network(list: &INetworkListManager) -> Result<Option<String>> {
    let networks = unsafe { list.GetNetworks(NLM_ENUM_NETWORK_CONNECTED)? };
    let mut ids = Vec::new();
    loop {
        let mut one: [Option<INetwork>; 1] = [None];
        unsafe { networks.Next(&mut one, None)? };
        let [Some(network)] = one else {
            break;
        };
        if unsafe { network.IsConnectedToInternet()? }.as_bool() {
            ids.push(unsafe { network.GetNetworkId()? }.to_u128());
        }
    }
    Ok(ids.into_iter().min().map(|id| format!("{id:032x}")))
}

fn is_metered(list: &INetworkListManager) -> Result<bool> {
    let Ok(costs) = list.cast::<INetworkCostManager>() else {
        return Ok(false);
    };
    let mut cost = 0;
    unsafe { costs.GetCost(&mut cost, std::ptr::null())? };
    let expensive = [
        NLM_CONNECTION_COST_FIXED,
        NLM_CONNECTION_COST_VARIABLE,
        NLM_CONNECTION_COST_OVERDATALIMIT,
        NLM_CONNECTION_COST_ROAMING,
    ];
    Ok(expensive.iter().any(|flag| cost & flag.0 as u32 != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_names_the_same_network_twice() {
        let first = current_network().unwrap();
        assert_eq!(first, current_network().unwrap());
        assert!(first.id.is_none_or(|id| id.len() == 32));
    }
}
