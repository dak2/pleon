def ca_g(n)
  raise "level #{n}" if n == 0
  begin
    ca_g(n - 1)
  rescue
    raise "level #{n}"
  end
end

ca_g(2)
