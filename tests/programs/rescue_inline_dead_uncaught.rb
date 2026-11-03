def rx_wrap
  yield
end

rx_wrap { raise "boom" }
