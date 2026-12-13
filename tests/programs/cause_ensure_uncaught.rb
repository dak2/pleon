def ca_f
  raise ArgumentError, "inner"
ensure
  raise "from ensure" if $!
end

ca_f
