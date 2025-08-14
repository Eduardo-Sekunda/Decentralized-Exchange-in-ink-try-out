#![cfg_attr(not(feature = "std"), no_main)]
#![cfg_attr(not(feature = "std"), no_std)]

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::uninlined_format_args
)]

use ink::prelude::{
    string::String,
    vec::Vec,
    collections::BTreeMap,
    };
use scale_info::prelude::format;
use sp_arithmetic::Permill;

const PRECISION: u128 = 1_000_000;

#[ink::contract]
mod automated_market_maker {
    use super::*;
    
    //Nessa sessão fica a definição de storage (ou as variáveis que vamos usar no contrato)
    #[ink(storage)]
    #[derive(Default)]
    pub struct Contract {
        trading_fee: Balance, //Taxa de câmbio cobrada à cada transação
        token1_balance: BTreeMap<AccountId, Balance>, //Quantidade de token1 pertencente à cada usuário
        token2_balance: BTreeMap<AccountId, Balance>, //Quantidade de token2 pertencente à cada usuário
        pool_total_token1: Balance, //Quantidade total de token1 travado no pool
        pool_total_token2: Balance, //Quantidade total de token2 travado no pool
        total_shares: Balance, //Armazena a quantidade total de ações presentes no pool
        shares: BTreeMap<AccountId, Balance>, //Representa o percentual que o usuário tem das ações totais
    }

    #[ink(event)]
    pub struct FaucetUsed {
        #[ink(topic)]
        caller: AccountId,
        amount_token1: Balance,
        amount_token2: Balance,
    }

    #[derive(Debug, PartialEq, Eq, scale::Encode, scale::Decode)]
    #[cfg_attr(feature = "std", derive(scale_info::TypeInfo))]
    pub enum Error {
        InvalidPoolState(String),
        ZeroAmountNotAllowed(String),
        InsufficientShares(String),
        InsufficientUserShares(String),
        ZeroLiquidity(String),
        SlippageExceeded(String),
        InsufficientBalance(String),
        NonEquivalentValue(String),
        ThresholdNotReached(String),
        InsufficientLiquidity(String),
    }

    impl Error {
    // ===== CONSTRUTORES BÁSICOS (com mensagens padrão) =====
    pub fn invalid_pool_state() -> Self {
        Error::InvalidPoolState("Pool is in an invalid state".into()) //Pool está em estado inválido
    }

    pub fn zero_amount_not_allowed() -> Self {
        Error::ZeroAmountNotAllowed("Zero amounts are not allowed".into()) //Valor "0" não é permitido
    }

    // ===== CONSTRUTORES DINÂMICOS (com detalhes específicos) =====
    pub fn insufficient_shares(requested: Balance, available: Balance) -> Self {
        Error::InsufficientShares(
            //Requisitado "x" ações mas pool só tem "y"
            format!("Requested {} shares but pool only has {}", requested, available) 
        )
    }

    pub fn insufficient_user_shares(user: AccountId, requested: Balance, available: Balance) -> Self {
        Error::InsufficientUserShares(
            //Usuário "x" requsitou "y" ações mas tem somente "z" (y > z)
            format!("User {:?} requested {} shares but only has {}", user, requested, available) 
        )
    }

    pub fn zero_liquidity(token: &str) -> Self {
        Error::ZeroLiquidity(
            //Pool com liquidez zero para token "x"
            format!("Pool has zero liquidity for token {}", token)
        )
    }

    pub fn slippage_exceeded(max_slippage: Permill, actual_slippage: Permill) -> Self {
        Error::SlippageExceeded(
            // Deslizamento de preço "x" excedeu o máximo tolerado "y" 
            // (contexto: deslizamento é quando se tem um preço acima (raro) e abaixo (comum) do que você
            // colocou a ordem (share) para venda, então você perde geralmente (ou ganha as vezes) aquela diferença
            format!(
                "Slippage {} exceeded maximum allowed {}",
                actual_slippage.deconstruct(), 
                max_slippage.deconstruct()
            )
        )
    }

    pub fn insufficient_balance(token: &str, requested: Balance, available: Balance) -> Self {
        Error::InsufficientBalance(
            // Saldo do token "x" insuficiente. Requisitado: "y". Disponível: "z" (y > z)
            format!("Insufficient {} balance. Requested: {}, Available: {}", token, requested, available)
        )
    }

    pub fn non_equivalent_value(expected_ratio: (Balance, Balance), actual_ratio: (Balance, Balance)) -> Self {
        Error::NonEquivalentValue(
            // Proporção de tokens incompatível. Esperado "x", obtido "y" (x > y)
            format!("Token ratio mismatch. Expected {:?}, got {:?}", expected_ratio, actual_ratio)
        )
    }

    pub fn threshold_not_reached(threshold: Balance, actual: Balance) -> Self {
        Error::ThresholdNotReached(
            // Limite "x" não atingido (atual "y")
            format!("Threshold {} not reached (actual: {})", threshold, actual)
        )
    }

    pub fn insufficient_liquidity(token: &str, requested: Balance, available: Balance) -> Self {
        Error::InsufficientLiquidity(
            // Liquidez do token "x" insuficiente. Requisitado "y". Disponível "z" (y > z)
            format!("Insufficient {} liquidity. Requested: {}, Available: {}", token, requested, available)
        )
    }
}

    #[ink(impl)]
    impl Contract {

    fn integer_sqrt(n: u128) -> Option<u128> {
        if n < 2 {
            return Some(n);
        }
        let mut x = n;
        let mut y = (x + 1) / 2;
        while y < x {
            x = y;
            y = (x + n / x) / 2;
        }
        Some(x)
    }

    //Nessa sessão vai ficar o construtor
    //Se as taxas forem abusivas (1000 ou maior do que 10%) ele zera
    #[ink(constructor)]
    pub fn new(_fees: Balance) -> Self {
        assert!(_fees < 1000, "Fee must be less than 1000 basis points (10%)");
    
        Self {
            trading_fee: _fees, // Agora sabemos que _fees está sempre no intervalo válido
            ..Default::default()
        }
    }


    // Aqui teremos a lógica de negócios e funções essenciais tais qual:
    // - Adicionar liquidez ao pool (ou seja você coloca dois tokens em determinada proporção, gerando liquidez)
    #[ink(message)]
pub fn provide_liquidity(
    &mut self,
    amount_token1: Balance,
    amount_token2: Balance,
) -> Result<Balance, Error> {
    if amount_token1 == 0 || amount_token2 == 0 {
        return Err(Error::zero_amount_not_allowed());
    }

    let caller = self.env().caller();
    let user_token1_balance = *self.token1_balance.get(&caller).unwrap_or(&0);
    let user_token2_balance = *self.token2_balance.get(&caller).unwrap_or(&0);

    if user_token1_balance < amount_token1 {
        return Err(Error::insufficient_balance(
            "Token1",
            amount_token1,
            user_token1_balance,
        ));
    }

    if user_token2_balance < amount_token2 {
        return Err(Error::insufficient_balance(
            "Token2",
            amount_token2,
            user_token2_balance,
        ));
    }

    let new_shares = if self.total_shares == 0 {
        match Self::integer_sqrt(amount_token1.checked_mul(amount_token2).ok_or(Error::invalid_pool_state())?) {
            Some(shares) => shares,
            None => return Err(Error::invalid_pool_state()),
        }
    } else {
        if self.pool_total_token1 == 0 {
            return Err(Error::invalid_pool_state());
        }
        amount_token1.checked_mul(self.total_shares)
            .and_then(|v| v.checked_div(self.pool_total_token1))
            .ok_or(Error::invalid_pool_state())?
    };

    self.token1_balance.entry(caller).and_modify(|b| *b -= amount_token1).or_insert(0);
    self.token2_balance.entry(caller).and_modify(|b| *b -= amount_token2).or_insert(0);

    self.pool_total_token1 = self.pool_total_token1.checked_add(amount_token1).ok_or(Error::invalid_pool_state())?;
    self.pool_total_token2 = self.pool_total_token2.checked_add(amount_token2).ok_or(Error::invalid_pool_state())?;
    self.shares.entry(caller).and_modify(|s| *s += new_shares).or_insert(new_shares);
    self.total_shares = self.total_shares.checked_add(new_shares).ok_or(Error::invalid_pool_state())?;

    Ok(new_shares)
}

    // - Swap (seria como um câmbio de uma moeda para outra, segue a fórmula X * Y = K)
    #[ink(message)]
    pub fn estimate_swap_token1_for_given_token1 (
        &self,
        _amount_token_1: Balance,
    ) -> Result<Balance, Error> {

        //Se não tiver token1, nem tem como fazer a troca
        if _amount_token_1 == 0 {
            return Err(Error::zero_amount_not_allowed());
        }

        //Quantidade após taxa
        let amount_after_fee = _amount_token_1 * (1000 - self.trading_fee) / 1000;

        //Fórmula: X * Y = K
        //Novo x = x0 + Δx
        //Novo y = y0 - Δy
        //(x0 + Δx) * (y0 - Δy) = x0 * y0
        //Resolvendo para Δy:
        let numerator = amount_after_fee * self.pool_total_token2;
        let denominator = self.pool_total_token1 + amount_after_fee;
        let amount_token2_out = numerator / denominator;

        //Se tentar retirar mais do que tem no pool, gera erro
        if amount_token2_out >= self.pool_total_token2 {
            return Err(Error::insufficient_liquidity(
                "Token2",
                amount_token2_out,
                self.pool_total_token2.saturating_sub(1)
            ));
        }

        Ok(amount_token2_out)
    }

    #[ink(message)]
    pub fn estimate_swap_token1_for_given_token2 (
        &self,
        _amount_token1: Balance,
    ) -> Result<Balance, Error> {
        if _amount_token1 == 0 {
            return Err(Error::zero_amount_not_allowed());
        }

        if _amount_token1 >= self.pool_total_token2 {
            return Err(Error::insufficient_liquidity(
                "Token2",
                _amount_token1,
                self.pool_total_token2.saturating_sub(1)
            ));
        }

        let numerator = _amount_token1 * self.pool_total_token1;
        let denominator = self.pool_total_token2 - _amount_token1;
        let amount_token1_before_fee = numerator / denominator;

        let amount_token1_in = (amount_token1_before_fee * 1000) / (1000 - self.trading_fee);

        Ok(amount_token1_in)
    }

    #[ink(message)]
    pub fn estimate_swap_for_given_token2(&self, _amount_token2: Balance) -> Result<Balance, Error> {
        if _amount_token2 == 0 {
            return Err(Error::zero_amount_not_allowed());
        }

        if _amount_token2 >= self.pool_total_token2 {
            return Err(Error::insufficient_liquidity(
                "Token2",
                _amount_token2,
                self.pool_total_token2.saturating_sub(1)
            ));
        }

        let numerator = _amount_token2 * self.pool_total_token1;
        let denominator = self.pool_total_token2 - _amount_token2;
        let amount_token1_before_fee = numerator / denominator;

        let amount_token1_in = (amount_token1_before_fee * 1000) / (1000 - self.trading_fee);

        Ok(amount_token1_in)
    }

    // - Remover liquidez do pool (é quando você tira os tokens do pool, é como se você tirasse dinheiro
    // investido de um fundo para voltar ele pra sua conta)
    #[ink(message)]
    pub fn get_withdraw_estimation(&self, _share: Balance) -> Result<(Balance, Balance), Error> {
        if _share == 0 {
            return Err(Error::zero_amount_not_allowed());
        }

        if _share > self.total_shares {
            return Err(Error::insufficient_shares(_share, self.total_shares));
        }

        let fraction = if self.total_shares == 0 {
            return Err(Error::invalid_pool_state());
        } else {
            (_share * PRECISION) / self.total_shares
        };

        let token1_out = (self.pool_total_token1 * fraction) / PRECISION;
        let token2_out = (self.pool_total_token2 * fraction) / PRECISION;

        if token1_out == 0  {
            return Err(Error::insufficient_liquidity(
                "Token1",
                token1_out,
                self.pool_total_token1  
            ));
        }

        if token2_out == 0 {
            return Err(Error::insufficient_liquidity(
                "Token2",
                token2_out,
                self.pool_total_token2
            ));    
        }

        Ok((token1_out, token2_out))
    }


    #[ink(message)]
    pub fn withdraw(&mut self, _share: Balance) -> Result<(Balance, Balance), Error> {

        let caller = self.env().caller();
        let user_shares = self.shares.get(&caller).unwrap_or(&0).clone(); 

        if _share == 0 {
            return Err(Error::zero_amount_not_allowed());
        }

        if user_shares <= _share {
            return Err(Error::insufficient_user_shares(caller, _share, user_shares));
        }

        let (token1_out, token2_out) = self.get_withdraw_estimation(_share)?;

        self.shares.entry(caller).and_modify(|shares| *shares -= _share).or_insert(0);

        self.total_shares -= _share;

        self.pool_total_token1 -= token1_out;
        self.pool_total_token2 -= token2_out;

        self.token1_balance
            .entry(caller)
            .and_modify(|balance| *balance += token1_out)
            .or_insert(token1_out);


        self.token2_balance
            .entry(caller)
            .and_modify(|balance| *balance += token2_out)
            .or_insert(token2_out);

        Ok((token1_out, token2_out))

    }

    //Aqui nessa seção trataremos de erros e teremos os utilitários

    
#[ink(message)]
pub fn faucet_brrr(&mut self, amount_token1: Balance, amount_token2: Balance) -> Result<(), Error> {
    let caller = self.env().caller();

    if amount_token1 == 0 && amount_token2 == 0 {
        return Err(Error::zero_amount_not_allowed());
    }

    if amount_token1 > 0 {
        self.token1_balance
            .entry(caller)
            .and_modify(|balance| *balance += amount_token1)
            .or_insert(amount_token1);
    }

    if amount_token2 > 0 {
        self.token2_balance
            .entry(caller)
            .and_modify(|balance| *balance += amount_token2)
            .or_insert(amount_token2);
    }
    
    self.env().emit_event(FaucetUsed {
        caller,
        amount_token1,
        amount_token2,
    });

    Ok(())
}

    // - Curva constante de liquidez de um pool
    pub fn get_k(&self) -> Balance {
        self.pool_total_token1 * self.pool_total_token2
    }


    pub fn get_information_portfolio(&self) -> (Balance, Balance, Balance) {
        let caller = self.env().caller();
        let token1 = self.token1_balance.get(&caller).unwrap_or(&0).clone();
        let token2 = self.token2_balance.get(&caller).unwrap_or(&0).clone();
        let shares = self.shares.get(&caller).unwrap_or(&0).clone();
        (token1, token2, shares)
    }

    pub fn get_pool_details(&self) -> (Balance, Balance, Balance, Balance) {
         (
            self.pool_total_token1,  // Quantidade total de token1 no pool
            self.pool_total_token2,  // Quantidade total de token2 no pool
            self.total_shares,       // Total de shares (cotas) emitidas
            self.trading_fee         // Taxa de trading (ex: 3 para 0.3%)
        )
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use ink::env::{test, DefaultEnvironment};

    // Helper para configurar o caller e balance
    fn set_caller(caller: AccountId, balance: Balance) {
        test::set_caller::<DefaultEnvironment>(caller);
        test::set_account_balance::<DefaultEnvironment>(caller, balance);
    }

    #[ink::test]
    fn new_works() {
        // Taxa válida
        let amm = automated_market_maker::Contract::new(30); // 0.3% fee
        assert_eq!(amm.trading_fee, 30);
        
        // Taxa inválida (deve falhar no assert)
        #[should_panic(expected = "Fee must be less than 1000 basis points")]
        let _ = automated_market_maker::Contract::new(1000);
    }

    #[ink::test]
    fn provide_liquidity_works() {
        let mut amm = Contract::new(0);
        let accounts = test::default_accounts();
        set_caller(accounts.alice, 1000);

        // Primeiro depósito
        assert_eq!(amm.provide_liquidity(100, 100), Ok(100)); // sqrt(100*100)

        // Segundo depósito proporcional
        assert_eq!(amm.provide_liquidity(50, 50), Ok(50)); // (50 * 100)/100
    }

    #[ink::test]
    fn provide_liquidity_fails() {
        let mut amm = Contract::new(0);
        let accounts = test::default_accounts();
        set_caller(accounts.alice, 100);

        // Valores zero
        assert_eq!(
            amm.provide_liquidity(0, 100),
            Err(Error::zero_amount_not_allowed())
        );

        // Saldo insuficiente
        assert_eq!(
            amm.provide_liquidity(101, 100),
            Err(Error::insufficient_balance("Token1", 101, 100))
        );

        // Proporção errada (depois do primeiro depósito)
        amm.provide_liquidity(100, 100).unwrap();
        assert_eq!(
            amm.provide_liquidity(100, 200),
            Err(Error::non_equivalent_value((100, 100), (100, 200)))
        );
    }

    #[ink::test]
    fn swap_estimations_work() {
        let mut amm = Contract::new(30); // 0.3% fee
        let accounts = test::default_accounts();
        set_caller(accounts.alice, 1000);
        amm.provide_liquidity(1000, 1000).unwrap();

        // Token1 -> Token2
        assert_eq!(amm.estimate_swap_token1_for_given_token1(100), Ok(97));
        
        // Token2 -> Token1
        assert_eq!(amm.estimate_swap_for_given_token2(100), Ok(103));
    }

    #[ink::test]
    fn withdraw_works() {
        let mut amm = Contract::new(0);
        let accounts = test::default_accounts();
        set_caller(accounts.alice, 1000);
        
        // Adiciona liquidez
        amm.provide_liquidity(100, 100).unwrap();
        
        // Remove 50%
        let (out1, out2) = amm.withdraw(50).unwrap();
        assert_eq!(out1, 50);
        assert_eq!(out2, 50);
        assert_eq!(amm.total_shares, 50);
    }

    #[ink::test]
    fn withdraw_fails() {
        let mut amm = Contract::new(0);
        let accounts = test::default_accounts();
        set_caller(accounts.alice, 1000);
        amm.provide_liquidity(100, 100).unwrap();

        // Shares zero
        assert_eq!(
            amm.withdraw(0),
            Err(Error::zero_amount_not_allowed())
        );

        // Shares insuficientes
        assert_eq!(
            amm.withdraw(101),
            Err(Error::insufficient_user_shares(accounts.alice, 101, 100))
        );
    }

    #[ink::test]
    fn faucet_works() {
        let mut amm = Contract::new(0);
        let accounts = test::default_accounts();
        set_caller(accounts.alice, 0);

        amm.faucet_brrr(100, 50).unwrap();
        assert_eq!(amm.token1_balance.get(&accounts.alice), Some(100));
        assert_eq!(amm.token2_balance.get(&accounts.alice), Some(50));
    }

    #[ink::test]
    fn k_constant_is_maintained() {
        let mut amm = Contract::new(30);
        let accounts = test::default_accounts();
        set_caller(accounts.alice, 10000);
        
        // Depósito inicial
        amm.provide_liquidity(1000, 1000).unwrap();
        let initial_k = amm.get_k();
        
        // Após swap
        amm.swap_token1_for_token2(100).unwrap();
        assert_eq!(amm.get_k(), initial_k);
        
        // Após withdraw
        amm.withdraw(500).unwrap();
        assert!(amm.get_k() < initial_k); // K deve diminuir quando liquidez é removida
    }

    #[ink::test]
    fn portfolio_info_works() {
        let mut amm = Contract::new(0);
        let accounts = test::default_accounts();
        set_caller(accounts.alice, 1000);
        amm.provide_liquidity(100, 100).unwrap();

        let (t1, t2, shares) = amm.get_information_portfolio();
        assert_eq!(t1, 0); // Saldo foi para o pool
        assert_eq!(t2, 0);
        assert_eq!(shares, 100);
    }
}


}



