def gbad_free
  yield(1)
  1
end

gbad_free { |x| x }
