use aes::Aes128;
use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};

pub const KEY_BYTES: usize = 16;

pub struct Cipher {
    encryptor: cfb8::Encryptor<Aes128>,
    decryptor: cfb8::Decryptor<Aes128>,
}

impl Cipher {
    /// AES/CFB8 streams with their own key and IV each way (26.4 StreamCryptoUtils.getCipher).
    pub fn with_ivs(outbound_key: &[u8], outbound_iv: &[u8], inbound_key: &[u8], inbound_iv: &[u8]) -> Option<Cipher> {
        Some(Cipher {
            encryptor: cfb8::Encryptor::new_from_slices(outbound_key, outbound_iv).ok()?,
            decryptor: cfb8::Decryptor::new_from_slices(inbound_key, inbound_iv).ok()?,
        })
    }

    pub fn encrypt(&mut self, bytes: &mut [u8]) {
        for byte in bytes {
            self.encryptor
                .encrypt_block_mut(GenericArray::from_mut_slice(std::slice::from_mut(byte)));
        }
    }

    pub fn decrypt(&mut self, bytes: &mut [u8]) {
        for byte in bytes {
            self.decryptor
                .decrypt_block_mut(GenericArray::from_mut_slice(std::slice::from_mut(byte)));
        }
    }
}
