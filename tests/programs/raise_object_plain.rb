class LayerError < StandardError
end

error = LayerError.new("down")
raise error
