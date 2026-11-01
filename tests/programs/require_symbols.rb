require_relative "require/weekday"

puts weekday_sym(0) == :sun
puts weekday_sym(1) == :sun
puts weekday_sym(1)
puts weekday_sym(1) == :"mon day"
